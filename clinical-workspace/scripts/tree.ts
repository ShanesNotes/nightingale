import { randomBytes } from 'node:crypto'
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs'
import { basename, dirname, join, parse, resolve, sep } from 'node:path'
import { parseReadModel } from '../src/chart-api.ts'
import { tree } from '../src/tree.ts'

const USAGE = 'usage: node scripts/tree.ts <folder> [service-url] [--save-chart <json-file>]'
const STATE_FILE = new URL('../.dev/state.json', import.meta.url)

function fail(reason: string): never {
  process.stderr.write(`tree: ${reason}\n`)
  process.exit(1)
}

type CliArgs = {
  readonly folder: string
  readonly serviceUrlArg: string | undefined
  readonly saveChartPath: string | undefined
}

function parseCliArgs(argv: readonly string[]): CliArgs {
  const positionals: string[] = []
  let saveChartPath: string | undefined

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i]
    if (arg === undefined) continue
    if (arg === '--save-chart') {
      if (saveChartPath !== undefined) fail('duplicate --save-chart option')
      const next = argv[i + 1]
      if (next === undefined || next.length === 0) fail('--save-chart requires a file path')
      saveChartPath = next
      i += 1
      continue
    }
    if (arg.startsWith('--save-chart=')) {
      if (saveChartPath !== undefined) fail('duplicate --save-chart option')
      const value = arg.slice('--save-chart='.length)
      if (value.length === 0) fail('--save-chart requires a file path')
      saveChartPath = value
      continue
    }
    if (arg.startsWith('-')) {
      fail(`unknown option ${arg}\n${USAGE}`)
    }
    positionals.push(arg)
  }

  if (positionals.length < 1 || positionals.length > 2) {
    fail(USAGE)
  }

  const folder = positionals[0]
  if (folder === undefined || folder.length === 0) {
    fail(`folder path cannot be empty\n${USAGE}`)
  }
  const serviceUrlArg = positionals[1]
  if (serviceUrlArg !== undefined && serviceUrlArg.length === 0) {
    fail(`service url cannot be empty\n${USAGE}`)
  }

  return { folder, serviceUrlArg, saveChartPath }
}

function resolveServiceUrl(positional: string | undefined): string {
  let candidate = positional
  if (candidate === undefined) {
    const envUrl = process.env['CHART_SERVICE_URL']
    if (envUrl !== undefined && envUrl.length > 0) candidate = envUrl
  }
  if (candidate === undefined && existsSync(STATE_FILE)) {
    let parsed: unknown
    try {
      parsed = JSON.parse(readFileSync(STATE_FILE, 'utf8'))
    } catch {
      fail('could not read .dev/state.json')
    }
    if (typeof parsed === 'object' && parsed !== null) {
      const service = Reflect.get(parsed, 'service')
      if (typeof service === 'object' && service !== null) {
        const url = Reflect.get(service, 'url')
        if (typeof url === 'string' && url.length > 0) candidate = url
      }
    }
  }
  if (candidate === undefined) {
    fail('no chart service URL given (pass [service-url], set CHART_SERVICE_URL, or start npm run dev)')
  }
  let parsedUrl: URL
  try {
    parsedUrl = new URL(candidate)
  } catch {
    fail(`invalid chart service URL: ${candidate}`)
  }
  if (parsedUrl.protocol !== 'http:' && parsedUrl.protocol !== 'https:') {
    fail(`chart service URL must use http or https: ${candidate}`)
  }
  return candidate.replace(/\/+$/, '')
}

function validateFolder(folderArg: string): string {
  if (folderArg.length === 0 || folderArg.includes('\0')) {
    fail('invalid target folder path')
  }
  const resolved = resolve(folderArg)
  if (resolved === parse(resolved).root) {
    fail(`refusing to write chart tree at filesystem root ${resolved}`)
  }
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

function pathsOverlap(a: string, b: string): boolean {
  return a === b || a.startsWith(`${b}${sep}`) || b.startsWith(`${a}${sep}`)
}

function validateSaveChartPath(saveChartArg: string, resolvedFolder: string): string {
  if (saveChartArg.length === 0 || saveChartArg.includes('\0')) {
    fail('invalid --save-chart file path')
  }
  const resolvedSave = resolve(saveChartArg)
  if (resolvedSave === parse(resolvedSave).root) {
    fail(`refusing to write chart snapshot at filesystem root ${resolvedSave}`)
  }
  if (
    pathsOverlap(resolvedSave, resolvedFolder) ||
    pathsOverlap(canonicalPath(resolvedSave), canonicalPath(resolvedFolder))
  ) {
    fail(`--save-chart path ${resolvedSave} overlaps target folder ${resolvedFolder}`)
  }
  return resolvedSave
}

function writeAtomicFile(targetPath: string, content: string): void {
  if (targetPath.includes('\0')) fail('invalid file path')
  const resolved = resolve(targetPath)
  if (resolved === parse(resolved).root) fail(`refusing to write file at filesystem root ${resolved}`)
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
  if (relPath.length === 0 || relPath.startsWith('/') || relPath.includes('\\') || relPath.includes('\0')) {
    fail(`invalid relative path in tree: ${relPath}`)
  }
  const segments = relPath.split('/')
  if (segments.some((segment) => segment.length === 0 || segment === '.' || segment === '..')) {
    fail(`unsafe path segment in tree: ${relPath}`)
  }
  const target = resolve(stagingDir, relPath)
  if (!target.startsWith(`${stagingDir}${sep}`)) {
    fail(`path escapes target directory: ${relPath}`)
  }
  return target
}

function writeTreeAtomically(resolvedFolder: string, files: ReadonlyMap<string, string>): void {
  let existsAsDir = false
  try {
    const stat = lstatSync(resolvedFolder)
    if (!stat.isDirectory()) {
      fail(`${resolvedFolder} exists and is not a directory`)
    }
    existsAsDir = true
  } catch (error) {
    if (!(typeof error === 'object' && error !== null && 'code' in error && error.code === 'ENOENT')) {
      throw error
    }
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

async function fetchChartText(serviceUrl: string): Promise<string> {
  const endpoint = `${serviceUrl}/api/chart`
  let response: Response
  try {
    response = await fetch(endpoint, { signal: AbortSignal.timeout(10_000) })
  } catch (error) {
    const detail = error instanceof Error ? error.message : String(error)
    fail(`could not reach ${endpoint}: ${detail}`)
  }
  if (!response.ok) {
    fail(`${endpoint} answered HTTP ${response.status}`)
  }
  return response.text()
}

async function main(): Promise<void> {
  const { folder, serviceUrlArg, saveChartPath } = parseCliArgs(process.argv.slice(2))
  const resolvedFolder = validateFolder(folder)
  const resolvedSaveChart = saveChartPath === undefined ? undefined : validateSaveChartPath(saveChartPath, resolvedFolder)
  const serviceUrl = resolveServiceUrl(serviceUrlArg)
  const rawText = await fetchChartText(serviceUrl)

  let rawJson: unknown
  try {
    rawJson = JSON.parse(rawText)
  } catch {
    fail(`${serviceUrl}/api/chart did not return valid JSON`)
  }

  const parsed = parseReadModel(rawJson)
  if (!parsed.ok) {
    fail(`chart service returned malformed chart data: ${parsed.reason}`)
  }

  if (resolvedSaveChart !== undefined) {
    writeAtomicFile(resolvedSaveChart, rawText)
  }

  const files = tree(parsed.value)
  writeTreeAtomically(resolvedFolder, files)
  process.stdout.write(`tree: wrote ${files.size} files to ${resolvedFolder}\n`)
}

main().catch((error: unknown) => {
  fail(error instanceof Error ? error.message : String(error))
})
