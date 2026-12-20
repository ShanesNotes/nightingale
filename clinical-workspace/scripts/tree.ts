import { randomBytes } from 'node:crypto'
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs'
import { basename, dirname, join, parse, resolve, sep } from 'node:path'
import { parseArgs } from 'node:util'
import { parseReadModel } from '../src/chart-api.ts'
import { parseAsOfClock, type PatientTime } from '../src/time.ts'
import { tree } from '../src/tree.ts'

const USAGE = 'usage: node scripts/tree.ts <folder> [service-url] [--save-chart <json-file>] [--as-of <clock|ns>] [--encounter]'
const STATE_FILE = new URL('../.dev/state.json', import.meta.url)

function fail(reason: string): never {
  process.stderr.write(`tree: ${reason}\n`)
  process.exit(1)
}

function parseCliArgs(argv: readonly string[]) {
  let parsed: { values: { 'save-chart'?: string[]; 'as-of'?: string[]; encounter?: boolean }; positionals: string[] }
  try {
    parsed = parseArgs({
      args: [...argv],
      options: {
        'save-chart': { type: 'string', multiple: true },
        'as-of': { type: 'string', multiple: true },
        encounter: { type: 'boolean' },
      },
      allowPositionals: true,
      strict: true,
    })
  } catch (error) {
    fail(`${error instanceof Error ? error.message : String(error)}\n${USAGE}`)
  }
  const saveChart = parsed.values['save-chart']
  if (saveChart !== undefined && saveChart.length > 1) fail('duplicate --save-chart option')
  const saveChartPath = saveChart?.[0]
  if (saveChart !== undefined && (saveChartPath === undefined || saveChartPath.length === 0)) fail('--save-chart requires a file path')
  const asOfRawList = parsed.values['as-of']
  if (asOfRawList !== undefined && asOfRawList.length > 1) fail('duplicate --as-of option')
  const asOfRaw = asOfRawList?.[0]
  let asOf: PatientTime | undefined
  if (asOfRawList !== undefined) {
    if (asOfRaw === undefined || asOfRaw.length === 0) fail('--as-of requires a clock or nanosecond instant')
    asOf = parseAsOfClock(asOfRaw) ?? fail(`invalid --as-of instant: ${asOfRaw}`)
  }
  const { positionals } = parsed
  if (positionals.length < 1 || positionals.length > 2) fail(USAGE)
  const folder = positionals[0]!
  if (folder.length === 0) fail(`folder path cannot be empty\n${USAGE}`)
  const serviceUrlArg = positionals[1]
  if (serviceUrlArg !== undefined && serviceUrlArg.length === 0) fail(`service url cannot be empty\n${USAGE}`)
  return { folder, serviceUrlArg, saveChartPath, asOf, encounter: parsed.values.encounter === true }
}

function resolveServiceUrl(positional: string | undefined): string {
  let candidate = positional ?? (process.env['CHART_SERVICE_URL'] || undefined)
  if (candidate === undefined && existsSync(STATE_FILE)) {
    let parsed: unknown
    try {
      parsed = JSON.parse(readFileSync(STATE_FILE, 'utf8'))
    } catch {
      fail('could not read .dev/state.json')
    }
    const service = typeof parsed === 'object' && parsed !== null ? Reflect.get(parsed, 'service') : undefined
    const url = typeof service === 'object' && service !== null ? Reflect.get(service, 'url') : undefined
    if (typeof url === 'string' && url.length > 0) candidate = url
  }
  if (candidate === undefined) fail('no chart service URL given (pass [service-url], set CHART_SERVICE_URL, or start npm run dev)')
  let parsedUrl: URL
  try {
    parsedUrl = new URL(candidate)
  } catch {
    fail(`invalid chart service URL: ${candidate}`)
  }
  if (parsedUrl.protocol !== 'http:' && parsedUrl.protocol !== 'https:') fail(`chart service URL must use http or https: ${candidate}`)
  return candidate.replace(/\/+$/, '')
}

function resolveSafePath(arg: string, what: string): string {
  if (arg.length === 0 || arg.includes('\0')) fail(`invalid ${what} path`)
  const resolved = resolve(arg)
  if (resolved === parse(resolved).root) fail(`refusing to write ${what} at filesystem root ${resolved}`)
  return resolved
}

function canonicalPath(resolvedPath: string): string {
  const tail: string[] = []
  let current = resolvedPath
  while (!existsSync(current)) {
    const parent = dirname(current)
    if (parent === current) return resolvedPath
    tail.unshift(basename(current))
    current = parent
  }
  return join(realpathSync(current), ...tail)
}

const pathsOverlap = (a: string, b: string): boolean => a === b || a.startsWith(`${b}${sep}`) || b.startsWith(`${a}${sep}`)

function writeAtomicFile(resolved: string, content: string): void {
  const parent = dirname(resolved)
  mkdirSync(parent, { recursive: true })
  const tmpFile = join(parent, `.${basename(resolved)}.tmp-${process.pid}-${randomBytes(6).toString('hex')}`)
  try {
    writeFileSync(tmpFile, content, 'utf8')
    renameSync(tmpFile, resolved)
  } catch (error) {
    try {
      rmSync(tmpFile, { force: true })
    } catch {}
    throw error
  }
}

function validateRelativePath(relPath: string, stagingDir: string): string {
  if (relPath.length === 0 || relPath.startsWith('/') || relPath.includes('\\') || relPath.includes('\0')) fail(`invalid relative path in tree: ${relPath}`)
  if (relPath.split('/').some((s) => s.length === 0 || s === '.' || s === '..')) fail(`unsafe path segment in tree: ${relPath}`)
  const target = resolve(stagingDir, relPath)
  if (!target.startsWith(`${stagingDir}${sep}`)) fail(`path escapes target directory: ${relPath}`)
  return target
}

function writeTreeAtomically(resolvedFolder: string, files: ReadonlyMap<string, string>): void {
  let existsAsDir = false
  try {
    if (!lstatSync(resolvedFolder).isDirectory()) fail(`${resolvedFolder} exists and is not a directory`)
    existsAsDir = true
  } catch (error) {
    if (!(typeof error === 'object' && error !== null && 'code' in error && error.code === 'ENOENT')) throw error
  }
  const parentDir = dirname(resolvedFolder)
  const baseName = basename(resolvedFolder)
  mkdirSync(parentDir, { recursive: true })
  const stagingDir = mkdtempSync(join(parentDir, `.${baseName}.tree-staging-`))
  try {
    for (const [relPath, content] of files) {
      const dest = validateRelativePath(relPath, stagingDir)
      mkdirSync(dirname(dest), { recursive: true })
      writeFileSync(dest, content, 'utf8')
    }
    if (!existsAsDir) {
      renameSync(stagingDir, resolvedFolder)
      return
    }
    const backupDir = join(parentDir, `.${baseName}.tree-backup-${process.pid}-${randomBytes(6).toString('hex')}`)
    renameSync(resolvedFolder, backupDir)
    try {
      renameSync(stagingDir, resolvedFolder)
    } catch (swapError) {
      try {
        renameSync(backupDir, resolvedFolder)
      } catch {}
      throw swapError
    }
    rmSync(backupDir, { recursive: true, force: true })
  } catch (error) {
    try {
      rmSync(stagingDir, { recursive: true, force: true })
    } catch {}
    throw error
  }
}

async function fetchChartText(serviceUrl: string, asOf: PatientTime | undefined): Promise<string> {
  const endpoint = asOf === undefined ? `${serviceUrl}/api/chart` : `${serviceUrl}/api/chart?as_of=${asOf}`
  let response: Response
  try {
    response = await fetch(endpoint, { signal: AbortSignal.timeout(10_000) })
  } catch (error) {
    fail(`could not reach ${endpoint}: ${error instanceof Error ? error.message : String(error)}`)
  }
  if (!response.ok) fail(`${endpoint} answered HTTP ${response.status}`)
  return response.text()
}

async function main(): Promise<void> {
  const { folder, serviceUrlArg, saveChartPath, asOf, encounter } = parseCliArgs(process.argv.slice(2))
  const resolvedFolder = resolveSafePath(folder, 'target folder')
  const resolvedSaveChart = saveChartPath === undefined ? undefined : resolveSafePath(saveChartPath, '--save-chart file')
  if (resolvedSaveChart !== undefined && (pathsOverlap(resolvedSaveChart, resolvedFolder) || pathsOverlap(canonicalPath(resolvedSaveChart), canonicalPath(resolvedFolder)))) {
    fail(`--save-chart path ${resolvedSaveChart} overlaps target folder ${resolvedFolder}`)
  }
  const serviceUrl = resolveServiceUrl(serviceUrlArg)
  const rawText = await fetchChartText(serviceUrl, asOf)
  let rawJson: unknown
  try {
    rawJson = JSON.parse(rawText)
  } catch {
    fail(`${serviceUrl}/api/chart did not return valid JSON`)
  }
  const parsed = parseReadModel(rawJson)
  if (!parsed.ok) fail(`chart service returned malformed chart data: ${parsed.reason}`)
  if (resolvedSaveChart !== undefined) writeAtomicFile(resolvedSaveChart, rawText)
  const files = tree(parsed.value, { projection: encounter ? 'encounter' : 'full' })
  writeTreeAtomically(resolvedFolder, files)
  process.stdout.write(`tree: wrote ${files.size} files to ${resolvedFolder}\n`)
}

main().catch((error: unknown) => {
  fail(error instanceof Error ? error.message : String(error))
})
