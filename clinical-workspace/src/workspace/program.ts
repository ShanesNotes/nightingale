import { Effect, Equal, Schema, Stream } from 'effect'
import { Command, Subscription, type Update } from 'foldkit'
import { defineMessageUnion } from 'foldkit/message'
import { type BeliefSnapshot, isBeliefSnapshot, parseBeliefSnapshots } from '../belief.ts'
import {
  type EntryView,
  parseReadModel,
  parseWriteResult,
  type ReadModel,
  type Refusal,
  ROSTER,
  type WriteResult,
} from '../chart-api.ts'
import { blankContent, type EntryKind, isEntryKind } from '../entry-kinds.ts'
import {
  add,
  clampTime,
  formatClock,
  formatExactClock,
  isPatientTime,
  isWallTime,
  parseAsOfClock,
  parseClock,
  type PatientTime,
  seconds,
  wallTime,
} from '../time.ts'
import { type DebriefStateSnapshot, isDebriefStateSnapshot } from '../tree.ts'
import * as client from './client.ts'
import { contentText } from './content.ts'

const ReadModelSchema = Schema.declare((value: unknown): value is ReadModel => parseReadModel(value).ok)
const WriteResultSchema = Schema.declare((value: unknown): value is WriteResult => parseWriteResult(value).ok)
const WallTimeSchema = Schema.declare(isWallTime)
const PatientTimeSchema = Schema.declare(isPatientTime)
const KindSchema = Schema.declare(isEntryKind)
const BeliefSnapshotSchema = Schema.declare(isBeliefSnapshot)
const DebriefStateSchema = Schema.declare(isDebriefStateSnapshot)
const Fields = Schema.Record(Schema.String, Schema.String)
const Draft = Schema.Struct({ content: Fields, care: Schema.String })

const NewEntryRequest = Schema.Struct({
  patient: Schema.String,
  author: Schema.String,
  kind: KindSchema,
  content: Fields,
  care: Schema.NullOr(Schema.Number),
})

const AmendmentRequest = Schema.Struct({
  patient: Schema.String,
  author: Schema.String,
  entry: Schema.String,
  replaces: Schema.Number,
  kind: KindSchema,
  content: Fields,
  care: Schema.NullOr(Schema.Number),
})

const Write = Schema.Union([
  Schema.Struct({ kind: Schema.Literal('new entry'), request: NewEntryRequest }),
  Schema.Struct({ kind: Schema.Literal('amendment'), request: AmendmentRequest }),
])
type Write = typeof Write.Type

export const Model = Schema.Struct({
  screen: Schema.Literals(['open', 'closed']),
  mode: Schema.Literals(['encounter', 'debrief']),
  allowLiveBelief: Schema.Boolean,
  asOf: Schema.NullOr(PatientTimeSchema),
  asOfInput: Schema.String,
  asOfNotice: Schema.String,
  beliefOpen: Schema.Boolean,
  beliefInput: Schema.String,
  beliefError: Schema.NullOr(Schema.String),
  beliefSnapshots: Schema.Array(BeliefSnapshotSchema),
  debriefState: Schema.NullOr(DebriefStateSchema),
  latest: Schema.NullOr(ReadModelSchema),
  answering: Schema.Boolean,
  heard: Schema.NullOr(WallTimeSchema),
  checked: Schema.NullOr(WallTimeSchema),
  read: Schema.Literals(['idle', 'in flight', 'in flight, another due']),
  author: Schema.String,
  drafts: Schema.Struct({ vital: Draft, note: Draft }),
  notice: Schema.Struct({ about: KindSchema, text: Schema.String }),
  selected: Schema.NullOr(Schema.String),
  showingVersions: Schema.NullOr(Schema.String),
  editing: Schema.NullOr(Schema.Struct({ entry: Schema.String, replaces: Schema.Number, kind: KindSchema, content: Fields, care: Schema.String })),
  writing: Schema.NullOr(Write),
  unanswered: Schema.NullOr(Schema.Struct({ writeId: Schema.String, write: Write })),
})
export type Model = typeof Model.Type

export const Message = defineMessageUnion({
  Polled: { at: WallTimeSchema },
  GotChart: { chart: ReadModelSchema, at: WallTimeSchema },
  GotChartAsOf: { chart: ReadModelSchema, asOf: PatientTimeSchema, at: WallTimeSchema },
  ChartUnanswered: { at: WallTimeSchema },
  EnteredDebrief: {},
  ReturnedToLive: {},
  ScrubbedAsOf: { asOf: PatientTimeSchema },
  ShiftedAsOf: { deltaSeconds: Schema.Number },
  TypedAsOfClock: { text: Schema.String },
  SubmittedAsOfClock: {},
  ToggledBeliefPanel: {},
  TypedBeliefJson: { text: Schema.String },
  ClickedLoadBelief: {},
  LoadedBeliefJson: { raw: Schema.String },
  ClickedClearBelief: {},
  SetDebriefState: { state: Schema.NullOr(DebriefStateSchema) },
  ChoseAuthor: { author: Schema.String },
  TypedField: { kind: KindSchema, field: Schema.String, text: Schema.String },
  TypedCare: { kind: KindSchema, text: Schema.String },
  ClickedChart: { kind: KindSchema },
  Wrote: { result: WriteResultSchema },
  WriteUnanswered: { writeId: Schema.String },
  ClickedEntry: { entry: Schema.String },
  ClickedVersions: { entry: Schema.String },
  ClickedEdit: { entry: Schema.String },
  TypedEditField: { field: Schema.String, text: Schema.String },
  TypedEditCare: { text: Schema.String },
  ClickedSaveEdit: {},
  ClickedCancelEdit: {},
  ClickedClose: {},
  ClickedReopen: {},
})
export type Message = typeof Message.Type

type Return = Update.Return<Model, Message>

export type WorkspaceInitOptions = {
  readonly allowLiveBelief?: boolean
  readonly initialBeliefJson?: string
  readonly debriefState?: DebriefStateSnapshot | null
}

export const FetchChart = Command.define('FetchChart', {
  messages: [Message.GotChart, Message.ChartUnanswered],
  execute: Effect.promise(async () => {
    const chart = await client.chart()
    const at = wallTime(Date.now())
    return chart === undefined ? Message.ChartUnanswered({ at }) : Message.GotChart({ chart, at })
  }),
})

export const FetchChartAsOf = Command.define('FetchChartAsOf', {
  args: { asOf: PatientTimeSchema },
  messages: [Message.GotChartAsOf, Message.ChartUnanswered],
  execute: ({ asOf }) =>
    Effect.promise(async () => {
      const chart = await client.chart(asOf)
      const at = wallTime(Date.now())
      return chart === undefined ? Message.ChartUnanswered({ at }) : Message.GotChartAsOf({ chart, asOf, at })
    }),
})

const posting = (post: (writeId: string) => Promise<WriteResult | undefined>, writeId: string | null) =>
  Effect.promise(async () => {
    const id = writeId ?? crypto.randomUUID()
    const result = await post(id)
    return result === undefined ? Message.WriteUnanswered({ writeId: id }) : Message.Wrote({ result })
  })

export const PostEntry = Command.define('PostEntry', {
  args: { request: NewEntryRequest, writeId: Schema.NullOr(Schema.String) },
  messages: [Message.Wrote, Message.WriteUnanswered],
  execute: ({ request, writeId }) => posting((id) => client.write('/api/entries', { ...request, writeId: id }), writeId),
})

export const PostAmendment = Command.define('PostAmendment', {
  args: { request: AmendmentRequest, writeId: Schema.NullOr(Schema.String) },
  messages: [Message.Wrote, Message.WriteUnanswered],
  execute: ({ request, writeId }) => posting((id) => client.write('/api/amendments', { ...request, writeId: id }), writeId),
})

export const subscriptions = Subscription.make<Model, Message>()((entry) => ({
  poll: entry(
    { open: Schema.Boolean },
    {
      modelToDependencies: (model) => ({ open: model.screen === 'open' && model.mode === 'encounter' }),
      dependenciesToStream: ({ open }) =>
        open ? Stream.tick('1 second').pipe(Stream.map(() => Message.Polled({ at: wallTime(Date.now()) }))) : Stream.empty,
    },
  ),
}))

function refusedWords(refusal: Refusal): string {
  switch (refusal.kind) {
    case 'unknown entry kind':
      return 'The chart does not know this kind of entry; nothing was charted.'
    case 'content does not fit kind':
      return `${refusal.reason}; nothing was charted.`
    case 'entry kind differs':
      return 'An amendment must keep the entry kind; nothing was charted.'
    case 'amendment changes a fixed field':
      return `An amendment cannot change the ${refusal.field} of the entry it amends; nothing was charted.`
    case 'another patient':
      return 'That write names another patient; nothing was charted.'
    case 'care time after now':
      return 'The care time is after now; nothing was charted.'
    case 'no such entry':
      return 'That entry does not exist; nothing was charted.'
    case 'not the current version':
      return 'Someone charted a newer version first; nothing was charted.'
    case 'write id reused with other content':
      return 'The chart holds another write under this write id; nothing was charted.'
    case 'malformed':
      return 'The chart service could not read the write; nothing was charted.'
  }
}

const UNANSWERED: Readonly<Record<Write['kind'], string>> = {
  'new entry': 'The chart service did not answer, so the entry may already be in the chart. Charting it again unchanged cannot chart it twice.',
  amendment: 'The chart service did not answer, so the new version may already be in the chart. Saving it again unchanged cannot chart it twice.',
}

const blankDraft = (kind: EntryKind) => ({ content: blankContent(kind), care: '' })

export function init(options: WorkspaceInitOptions = {}): Return {
  let beliefSnapshots: readonly BeliefSnapshot[] = []
  let beliefError: string | null = null
  const beliefInput = options.initialBeliefJson ?? ''
  if (beliefInput.trim() !== '') {
    const parsed = parseBeliefSnapshots(beliefInput)
    if (parsed.ok) beliefSnapshots = parsed.value
    else beliefError = parsed.reason
  }
  return {
    model: {
      screen: 'open',
      mode: 'encounter',
      allowLiveBelief: options.allowLiveBelief === true,
      asOf: null,
      asOfInput: '',
      asOfNotice: '',
      beliefOpen: beliefSnapshots.length > 0 || beliefError !== null,
      beliefInput,
      beliefError,
      beliefSnapshots: [...beliefSnapshots],
      debriefState: options.debriefState ?? null,
      latest: null,
      answering: false,
      heard: null,
      checked: null,
      read: 'idle',
      author: ROSTER[0]?.id ?? '',
      drafts: { vital: blankDraft('vital'), note: blankDraft('note') },
      notice: { about: 'vital', text: '' },
      selected: null,
      showingVersions: null,
      editing: null,
      writing: null,
      unanswered: null,
    },
  }
}

const told = (model: Model, about: EntryKind, text: string): Model => ({ ...model, notice: { about, text } })

const redrafted = (model: Model, kind: EntryKind, draft: Partial<Model['drafts'][EntryKind]>): Model => ({
  ...model,
  drafts: { ...model.drafts, [kind]: { ...model.drafts[kind], ...draft } },
})

function careTime(text: string): { readonly ok: true; readonly care: number | null } | { readonly ok: false } {
  const trimmed = text.trim()
  if (trimmed === '') return { ok: true, care: null }
  const time = parseClock(trimmed)
  return time === undefined ? { ok: false } : { ok: true, care: time }
}

function send(model: Model, write: Write, notice: string): Return {
  const { unanswered } = model
  const writeId = unanswered !== null && Equal.equals(unanswered.write, write) ? unanswered.writeId : null
  const command = write.kind === 'new entry' ? PostEntry({ request: write.request, writeId }) : PostAmendment({ request: write.request, writeId })
  return { model: { ...told(model, write.request.kind, notice), writing: write }, commands: [command] }
}

const reading = (model: Model): Return =>
  model.mode === 'debrief' && model.asOf !== null
    ? { model: { ...model, read: 'in flight' }, commands: [FetchChartAsOf({ asOf: model.asOf })] }
    : { model: { ...model, read: 'in flight' }, commands: [FetchChart()] }

function readChart(model: Model): Return {
  if (model.screen === 'closed') return { model }
  return model.read === 'idle' ? reading(model) : { model: { ...model, read: 'in flight, another due' } }
}

function readAnswered(model: Model): Return {
  const idle: Model = { ...model, read: 'idle' }
  return model.read === 'in flight, another due' ? readChart(idle) : { model: idle }
}

function scrubTo(model: Model, desired: PatientTime): Return {
  if (model.latest === null) {
    return { model: { ...model, asOfNotice: 'Wait for the chart service before scrubbing.' } }
  }
  const target = clampTime(desired, model.latest.run.start, model.latest.run.end)
  return readChart({
    ...model,
    mode: 'debrief',
    asOf: target,
    asOfInput: formatExactClock(target),
    asOfNotice: '',
    editing: null,
  })
}

function loadBeliefInto(model: Model, raw: string): Model {
  if (model.mode === 'encounter' && !model.allowLiveBelief) return model
  const parsed = parseBeliefSnapshots(raw)
  return parsed.ok
    ? { ...model, beliefOpen: true, beliefInput: raw, beliefError: null, beliefSnapshots: [...parsed.value] }
    : { ...model, beliefOpen: true, beliefInput: raw, beliefError: parsed.reason, beliefSnapshots: [] }
}

function wrote(model: Model, write: Write, result: WriteResult): Return {
  const { kind } = write.request
  if (result.kind === 'refused') return { model: told(model, kind, refusedWords(result.refusal)) }
  const { entry } = result
  const did = entry.number > 1 ? 'Amended' : 'Charted'
  const answered = write.kind === 'new entry' ? redrafted(model, kind, blankDraft(kind)) : { ...model, editing: null }
  return readChart({ ...told(answered, kind, `${did} ${entry.kind === 'note' ? 'note' : contentText(entry)} as ${entry.author.name}.`), showingVersions: null })
}

const entryOf = (model: Model, entry: string): EntryView | undefined => model.latest?.entries.find((e) => e.entry === entry)

const DRAFTING: ReadonlySet<Message['_tag']> = new Set([
  'ChoseAuthor',
  'TypedField',
  'TypedCare',
  'ClickedChart',
  'ClickedEdit',
  'TypedEditField',
  'TypedEditCare',
  'ClickedSaveEdit',
  'ClickedCancelEdit',
])

const UNREADABLE_CARE = 'The care time is not HH:MM:SS; nothing was charted.'

export function update(model: Model, message: Message): Return {
  if ((model.writing !== null || model.mode === 'debrief') && DRAFTING.has(message._tag)) return { model }
  return Message.match<Return>(message, {
    Polled: ({ at }) => {
      if (model.mode !== 'encounter') return { model }
      return model.read === 'idle' ? reading({ ...model, checked: at }) : { model: { ...model, checked: at } }
    },
    GotChart: ({ chart, at }) => {
      if (model.screen === 'closed') return readAnswered(model)
      if (model.mode === 'debrief') return readAnswered({ ...model, read: 'in flight, another due' })
      return readAnswered({ ...model, latest: chart, answering: true, heard: at, checked: at })
    },
    GotChartAsOf: ({ chart, asOf, at }) => {
      if (model.screen === 'closed') return readAnswered(model)
      if (model.mode !== 'debrief' || model.asOf !== asOf) return readAnswered({ ...model, read: 'in flight, another due' })
      return readAnswered({ ...model, latest: chart, answering: true, heard: at, checked: at })
    },
    ChartUnanswered: ({ at }) => readAnswered({ ...model, answering: false, checked: at }),
    EnteredDebrief: () => {
      if (model.latest === null) return { model }
      return scrubTo(model, model.latest.now)
    },
    ReturnedToLive: () =>
      readChart({
        ...model,
        mode: 'encounter',
        asOf: null,
        asOfInput: '',
        asOfNotice: '',
        beliefOpen: model.allowLiveBelief ? model.beliefOpen : false,
      }),
    ScrubbedAsOf: ({ asOf }) => scrubTo(model, asOf),
    ShiftedAsOf: ({ deltaSeconds }) => {
      if (model.latest === null) return { model }
      const base = model.asOf ?? model.latest.now
      const raw = base + deltaSeconds * 1_000_000_000
      const target = raw < 0 ? model.latest.run.start : isPatientTime(raw) ? raw : model.latest.run.end
      return scrubTo(model, target)
    },
    TypedAsOfClock: ({ text }) => ({ model: { ...model, asOfInput: text } }),
    SubmittedAsOfClock: () => {
      if (model.latest === null) return { model }
      const parsed = parseAsOfClock(model.asOfInput)
      if (parsed === undefined) {
        return { model: { ...model, asOfNotice: 'The as_of time must be HH:MM:SS(.ns) or integer nanoseconds.' } }
      }
      if (parsed < model.latest.run.start || parsed > model.latest.run.end) {
        return {
          model: {
            ...model,
            asOfNotice: `The as_of time must lie between ${formatClock(model.latest.run.start)} and ${formatClock(model.latest.run.end)}.`,
          },
        }
      }
      return scrubTo(model, parsed)
    },
    ToggledBeliefPanel: () => {
      if (model.mode === 'encounter' && !model.allowLiveBelief) return { model }
      return { model: { ...model, beliefOpen: !model.beliefOpen } }
    },
    TypedBeliefJson: ({ text }) => {
      if (model.mode === 'encounter' && !model.allowLiveBelief) return { model }
      return { model: { ...model, beliefInput: text } }
    },
    ClickedLoadBelief: () => ({ model: loadBeliefInto(model, model.beliefInput) }),
    LoadedBeliefJson: ({ raw }) => ({ model: loadBeliefInto(model, raw) }),
    ClickedClearBelief: () => ({ model: { ...model, beliefInput: '', beliefError: null, beliefSnapshots: [] } }),
    SetDebriefState: ({ state }) => ({ model: { ...model, debriefState: state } }),
    ChoseAuthor: ({ author }) => ({ model: { ...model, author } }),
    TypedField: ({ kind, field, text }) => ({ model: redrafted(model, kind, { content: { ...model.drafts[kind].content, [field]: text } }) }),
    TypedCare: ({ kind, text }) => ({ model: redrafted(model, kind, { care: text }) }),
    ClickedChart: ({ kind }) => {
      if (model.latest === null) return { model: told(model, kind, 'The chart has not loaded yet; nothing was charted.') }
      const { content, care } = model.drafts[kind]
      const when = careTime(care)
      if (!when.ok) return { model: told(model, kind, UNREADABLE_CARE) }
      return send(model, { kind: 'new entry', request: { patient: model.latest.run.patient, author: model.author, kind, content, care: when.care } }, 'Charting.')
    },
    Wrote: ({ result }) => (model.writing === null ? { model } : wrote({ ...model, writing: null, unanswered: null }, model.writing, result)),
    WriteUnanswered: ({ writeId }) =>
      model.writing === null
        ? { model }
        : { model: { ...told(model, model.writing.request.kind, UNANSWERED[model.writing.kind]), writing: null, unanswered: { writeId, write: model.writing } } },
    ClickedEntry: ({ entry }) => ({ model: { ...model, selected: entry, showingVersions: null, editing: null } }),
    ClickedVersions: ({ entry }) => ({ model: { ...model, showingVersions: model.showingVersions === entry ? null : entry } }),
    ClickedEdit: ({ entry }) => {
      const current = entryOf(model, entry)
      if (current === undefined) return { model }
      const content = Object.fromEntries(Object.entries(current.content).map(([field, value]) => [field, String(value)]))
      return { model: { ...model, editing: { entry: current.entry, replaces: current.number, kind: current.kind, content, care: formatClock(current.care) } } }
    },
    TypedEditField: ({ field, text }) => (model.editing === null ? { model } : { model: { ...model, editing: { ...model.editing, content: { ...model.editing.content, [field]: text } } } }),
    TypedEditCare: ({ text }) => (model.editing === null ? { model } : { model: { ...model, editing: { ...model.editing, care: text } } }),
    ClickedSaveEdit: () => {
      if (model.editing === null || model.latest === null) return { model }
      const { entry, replaces, kind, content, care } = model.editing
      const when = careTime(care)
      if (!when.ok) return { model: told(model, kind, UNREADABLE_CARE) }
      return send(model, { kind: 'amendment', request: { patient: model.latest.run.patient, author: model.author, entry, replaces, kind, content, care: when.care } }, 'Amending.')
    },
    ClickedCancelEdit: () => ({ model: { ...model, editing: null } }),
    ClickedClose: () => ({
      model: {
        ...told(model, model.notice.about, ''),
        screen: 'closed',
        mode: 'encounter',
        asOf: null,
        asOfInput: '',
        asOfNotice: '',
        latest: null,
        selected: null,
        showingVersions: null,
        editing: null,
      },
    }),
    ClickedReopen: () => readChart({ ...model, screen: 'open' }),
  })
}

export const selectedEntry = (model: Model) => (model.selected === null ? undefined : entryOf(model, model.selected))
export { add, seconds }
