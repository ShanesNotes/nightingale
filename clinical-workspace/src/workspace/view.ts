import type { Html, HtmlBuilder } from 'foldkit/html'
import {
  activeBeliefSnapshot,
  type BeliefGain,
  type BeliefHeadroomQuantile,
  type BeliefSnapshot,
} from '../belief.ts'
import { type EntryVersion, ROSTER } from '../chart-api.ts'
import { type EntryKind, kindFields } from '../entry-kinds.ts'
import { type ChartedValue, flowsheet, type MonitorCell } from '../flowsheet.ts'
import { type Feed, recordedMonitorSnapshotAt } from '../monitor/snapshot.ts'
import { type NoteRow, notes } from '../notes.ts'
import {
  add,
  type Duration,
  formatClock,
  formatDuration,
  formatExactClock,
  type PatientTime,
  SECOND,
  seconds,
  since,
} from '../time.ts'
import { VITALS, type VitalRow } from '../vitals.ts'
import { contentText } from './content.ts'
import { Message, type Model, selectedEntry } from './program.ts'

type H = HtmlBuilder<Message>

export type WorkspaceViewOptions = {
  readonly feed?: Feed
  readonly getFeed?: () => Feed | undefined
}

const minuteOf = (minute: PatientTime) => formatClock(minute).slice(0, 5)

const lateWords = (late: Duration) => (late > 0 ? `late by ${formatDuration(late)}` : 'on time')

const fmtMetric = (value: number): string => {
  if (Object.is(value, -0)) return '0'
  const abs = Math.abs(value)
  if (abs === 0 || Number.isInteger(value)) return String(value)
  return abs >= 10 ? value.toFixed(2) : abs >= 0.01 ? value.toFixed(4).replace(/0+$/, '').replace(/\.$/, '') : value.toExponential(2)
}

function monitorText(cell: MonitorCell, unit: string): string {
  switch (cell.kind) {
    case 'no statement':
      return 'no device statement'
    case 'no source':
      return 'no source'
    case 'readings': {
      const parts = [cell.latest === undefined ? 'no reading' : `${Math.round(cell.latest.value)} ${unit}`]
      if (cell.absent > 0) parts.push(`${cell.absent} absent`)
      if (cell.late > 0) parts.push(`${cell.late} late`)
      if (cell.missing > 0) parts.push(`${cell.missing} missing`)
      return parts.join(', ')
    }
  }
}

function chartedText(value: ChartedValue, unit: string): string {
  const { entry } = value
  const parts = [`${entry.content.value} ${unit} by ${entry.author.name}`, `care ${formatClock(entry.care)}`, `charted ${formatClock(entry.charted)}`]
  if (value.lateBy > 0) parts.push(`late by ${formatDuration(value.lateBy)}`)
  if (value.edited) parts.push('edited')
  return parts.join(', ')
}

const isLocked = (model: Model) => model.writing !== null || model.mode === 'debrief'

function fields(model: Model, h: H, kind: EntryKind, content: Readonly<Record<string, string>>, place: 'form' | 'editor', vitals: readonly VitalRow[]): Html[] {
  const locked = isLocked(model)
  return kindFields(kind)
    .filter((field) => place === 'form' || !field.fixed)
    .flatMap((field) => {
      const id = place === 'editor' ? `edit-${field.name}` : kind === 'vital' ? field.name : `${kind}-${field.name}`
      const changed = (text: string) => (place === 'editor' ? Message.TypedEditField({ field: field.name, text }) : Message.TypedField({ kind, field: field.name, text }))
      const attributes = [h.Id(id), h.Disabled(locked), h.Value(content[field.name] ?? '')]
      const options = kind === 'vital' && field.name === 'vital' ? vitals.map((row) => ({ value: row.vital, label: `${row.label} (${row.unit})` })) : field.input
      const control =
        typeof options !== 'string'
          ? h.select([...attributes, h.OnChange(changed)], options.map((option) => h.option([h.Value(option.value), h.Selected(option.value === content[field.name])], [option.label])))
          : options === 'multiline'
            ? h.textarea([...attributes, h.Rows(4), h.OnInput(changed)])
            : h.input([...attributes, h.OnInput(changed)])
      return [h.label([h.For(id)], [` ${field.label} `]), control]
    })
}

function clinician(model: Model, h: H): Html {
  return h.p([h.Id('clinician')], [
    h.label([h.For('author')], ['Charting as ']),
    h.select(
      [h.Id('author'), h.Disabled(isLocked(model)), h.OnChange((author) => Message.ChoseAuthor({ author }))],
      ROSTER.map((c) => h.option([h.Value(c.id), h.Selected(c.id === model.author)], [`${c.name} (${c.discipline})`])),
    ),
  ])
}

function careInput(model: Model, h: H, id: string, value: string, changed: (text: string) => Message, label: string): Html[] {
  return [
    h.label([h.For(id)], [label]),
    h.input([h.Id(id), h.Disabled(isLocked(model)), h.Value(value), h.Placeholder('now'), h.OnInput(changed)]),
  ]
}

const noticeAbout = (model: Model, kind: EntryKind) => (model.notice.about === kind ? model.notice.text : '')

function vitalForm(model: Model, h: H, vitals: readonly VitalRow[]): Html {
  const draft = model.drafts.vital
  return h.div([h.Id('charting')], [
    ...fields(model, h, 'vital', draft.content, 'form', vitals),
    ...careInput(model, h, 'care', draft.care, (text) => Message.TypedCare({ kind: 'vital', text }), ' Care time, HH:MM:SS or blank for now '),
    h.button([h.Id('chart'), h.Type('button'), h.Disabled(isLocked(model)), h.OnClick(Message.ClickedChart({ kind: 'vital' }))], ['Chart']),
  ])
}

function sheet(model: Model, h: H, vitals: readonly VitalRow[]): Html {
  if (model.latest === null) return h.p([h.Id('flowsheet')], ['The flowsheet shows once the chart service answers.'])
  const grid = flowsheet(model.latest, vitals)
  const minutes = grid.minutes.map(minuteOf)
  return h.table([h.Id('flowsheet')], [
    h.thead([], [h.tr([], [h.th([], ['Vital']), h.th([], ['Source']), ...minutes.map((m) => h.th([], [m]))])]),
    h.tbody(
      [],
      grid.rows.map((row) => {
        const name = (i: number) => `${row.vital.vital} ${row.source} ${minutes[i] ?? ''}`
        const factKind = row.source === 'monitor' ? 'observation' : 'chart'
        const cells =
          row.source === 'monitor'
            ? row.cells.map((cell, i) => h.td([h.DataAttribute('cell', name(i))], [monitorText(cell, row.vital.unit)]))
            : row.cells.map((cell, i) =>
                h.td(
                  [h.DataAttribute('cell', name(i))],
                  cell.entries.map((value) =>
                    h.button([h.Type('button'), h.OnClick(Message.ClickedEntry({ entry: value.entry.entry }))], [chartedText(value, row.vital.unit)]),
                  ),
                ),
              )
        return h.tr([h.DataAttribute('vital', row.vital.vital), h.DataAttribute('source', row.source), h.DataAttribute('fact-kind', factKind)], [
          h.th([], [`${row.vital.label} (${row.vital.unit})`]),
          h.td([], [row.source === 'monitor' ? 'monitor' : 'charted']),
          ...cells,
        ])
      }),
    ),
  ])
}

function editor(model: Model, h: H, vitals: readonly VitalRow[]): Html {
  if (model.editing === null || model.mode === 'debrief') return h.empty
  const writing = h.Disabled(isLocked(model))
  return h.div([h.Id('editing')], [
    ...fields(model, h, model.editing.kind, model.editing.content, 'editor', vitals),
    ...careInput(model, h, 'edit-care', model.editing.care, (text) => Message.TypedEditCare({ text }), ' Care time '),
    h.button([h.Id('save-edit'), h.Type('button'), writing, h.OnClick(Message.ClickedSaveEdit())], ['Save as a new version']),
    h.button([h.Id('cancel-edit'), h.Type('button'), writing, h.OnClick(Message.ClickedCancelEdit())], ['Cancel']),
  ])
}

const showingVersions = (model: Model, entry: string) => model.showingVersions === entry

function details(model: Model, h: H, vitals: readonly VitalRow[]): Html {
  const current = selectedEntry(model)
  if (current === undefined) return h.empty
  const late = current.charted > current.care ? `Late by ${formatDuration(since(current.charted, current.care))}` : 'Charted on time'
  const hasEarlier = current.earlier.length > 0
  const shown = hasEarlier && showingVersions(model, current.entry)
  return h.section([h.Id('details'), h.DataAttribute('fact-kind', 'chart')], [
    h.h2([], [contentText(current)]),
    h.p([], [`By ${current.author.name}, ${current.author.discipline}`]),
    h.p([], [`Patient ${current.patient}`]),
    h.p([], [`Care time ${formatClock(current.care)}`]),
    h.p([], [`Charted time ${formatClock(current.charted)}`]),
    h.p([], [late]),
    h.p([], [`Version ${current.number} of ${current.versions}`]),
    model.editing?.entry === current.entry && model.mode !== 'debrief'
      ? editor(model, h, vitals)
      : h.button([h.Id('edit'), h.Type('button'), h.Disabled(isLocked(model)), h.OnClick(Message.ClickedEdit({ entry: current.entry }))], ['Edit']),
    hasEarlier
      ? h.button([h.Id('versions-button'), h.Type('button'), h.OnClick(Message.ClickedVersions({ entry: current.entry }))], [shown ? 'Hide earlier versions' : 'Show earlier versions'])
      : h.empty,
    shown
      ? h.ul(
          [h.Id('versions')],
          [...current.earlier, current].map((v) => h.li([], [`Version ${v.number}: ${contentText(v)} by ${v.author.name}, care ${formatClock(v.care)}, charted ${formatClock(v.charted)}`])),
        )
      : h.empty,
  ])
}

function noteForm(model: Model, h: H, vitals: readonly VitalRow[]): Html {
  const draft = model.drafts.note
  return h.div([h.Id('note-form')], [
    ...fields(model, h, 'note', draft.content, 'form', vitals),
    h.div([], [
      ...careInput(model, h, 'note-care', draft.care, (text) => Message.TypedCare({ kind: 'note', text }), 'Care time, HH:MM:SS or blank for now '),
      h.button([h.Id('chart-note'), h.Type('button'), h.Disabled(isLocked(model)), h.OnClick(Message.ClickedChart({ kind: 'note' }))], ['Chart note']),
    ]),
  ])
}

function earlierVersions(h: H, versions: readonly EntryVersion[]): Html {
  return h.ol(
    [h.Id('versions')],
    versions.map((v) =>
      h.li([], [
        h.p([h.Class('note-head')], [`Version ${v.number} · ${v.author.name}, ${v.author.discipline} · care time ${formatClock(v.care)} · charted ${formatClock(v.charted)}`]),
        h.p([h.Class('note-text')], [v.kind === 'note' ? v.content.text : contentText(v)]),
      ]),
    ),
  )
}

function noteItem(model: Model, h: H, row: NoteRow, vitals: readonly VitalRow[]): Html {
  const { entry, lateBy, edited } = row
  const editing = model.editing?.entry === entry.entry && model.mode !== 'debrief'
  const shown = edited && showingVersions(model, entry.entry)
  const head = [`Care time ${formatClock(entry.care)}`, `${entry.author.name}, ${entry.author.discipline}`]
  if (edited) head.push(`edited, version ${entry.number} of ${entry.versions}`)
  return h.li([h.DataAttribute('entry', entry.entry), h.Class('note')], [
    h.p([h.Class('note-head')], [head.join(' · ')]),
    editing ? editor(model, h, vitals) : h.p([h.Class('note-text')], [entry.content.text]),
    h.p([h.Class('note-charted')], [`${edited ? `Version ${entry.number} charted` : 'Charted'} ${formatClock(entry.charted)}, ${lateWords(lateBy)}.`]),
    h.div([], [
      editing ? h.empty : h.button([h.Type('button'), h.DataAttribute('action', 'edit'), h.Disabled(isLocked(model)), h.OnClick(Message.ClickedEdit({ entry: entry.entry }))], ['Edit']),
      edited
        ? h.button([h.Type('button'), h.DataAttribute('action', 'versions'), h.OnClick(Message.ClickedVersions({ entry: entry.entry }))], [shown ? 'Hide earlier versions' : 'Show earlier versions'])
        : h.empty,
    ]),
    shown ? earlierVersions(h, entry.earlier) : h.empty,
  ])
}

function noteList(model: Model, h: H, vitals: readonly VitalRow[]): Html {
  if (model.latest === null) return h.p([h.Id('note-list')], ['The notes show once the chart service answers.'])
  const rows = notes(model.latest)
  if (rows.length === 0) return h.p([h.Id('note-list')], ['No notes charted yet.'])
  return h.ol([h.Id('note-list')], rows.map((row) => noteItem(model, h, row, vitals)))
}

function scrubberControls(model: Model, h: H): Html {
  const { latest } = model
  if (latest === null) return h.empty
  if (model.mode === 'encounter') {
    return h.div([h.Id('replay-controls'), h.DataAttribute('mode', 'encounter')], [
      h.button([h.Id('enter-debrief'), h.Type('button'), h.OnClick(Message.EnteredDebrief())], ['Replay / debrief']),
      ...(model.allowLiveBelief
        ? [
            h.button(
              [h.Id('toggle-belief'), h.Type('button'), h.OnClick(Message.ToggledBeliefPanel())],
              [model.beliefOpen ? 'Hide belief panel' : 'Show belief panel'],
            ),
          ]
        : []),
    ])
  }

  const asOf = model.asOf ?? latest.now
  const totalSeconds = Math.max(0, Math.floor((latest.run.end - latest.run.start) / SECOND))
  const offsetSeconds = Math.max(0, Math.min(totalSeconds, Math.floor((asOf - latest.run.start) / SECOND)))
  return h.section([h.Id('as-of-scrubber'), h.DataAttribute('mode', 'debrief')], [
    h.div([h.Class('scrubber-row')], [
      h.strong([h.Id('as-of-status')], [`Replay debrief as_of ${formatExactClock(asOf)} (read-only)`]),
      h.label([h.For('as-of-range')], ['Time ']),
      h.input([
        h.Id('as-of-range'),
        h.Type('range'),
        h.Min('0'),
        h.Max(String(totalSeconds)),
        h.Step('1'),
        h.Value(String(offsetSeconds)),
        h.OnInput((raw) => Message.ScrubbedAsOf({ asOf: add(latest.run.start, seconds(Number(raw))) })),
      ]),
      h.button([h.Id('as-of-back-10'), h.Type('button'), h.OnClick(Message.ShiftedAsOf({ deltaSeconds: -10 }))], ['-10 s']),
      h.button([h.Id('as-of-back-1'), h.Type('button'), h.OnClick(Message.ShiftedAsOf({ deltaSeconds: -1 }))], ['-1 s']),
      h.button([h.Id('as-of-fwd-1'), h.Type('button'), h.OnClick(Message.ShiftedAsOf({ deltaSeconds: 1 }))], ['+1 s']),
      h.button([h.Id('as-of-fwd-10'), h.Type('button'), h.OnClick(Message.ShiftedAsOf({ deltaSeconds: 10 }))], ['+10 s']),
      h.label([h.For('as-of-clock')], ['as_of ']),
      h.input([
        h.Id('as-of-clock'),
        h.Value(model.asOfInput),
        h.Placeholder('HH:MM:SS'),
        h.OnInput((text) => Message.TypedAsOfClock({ text })),
      ]),
      h.button([h.Id('as-of-go'), h.Type('button'), h.OnClick(Message.SubmittedAsOfClock())], ['Go to as_of']),
      h.button(
        [h.Id('toggle-belief'), h.Type('button'), h.OnClick(Message.ToggledBeliefPanel())],
        [model.beliefOpen ? 'Hide belief panel' : 'Show belief panel'],
      ),
      h.button([h.Id('return-live'), h.Type('button'), h.OnClick(Message.ReturnedToLive())], ['Return to live encounter']),
    ]),
    ...(model.asOfNotice !== '' ? [h.p([h.Id('as-of-notice'), h.AriaLive('polite')], [model.asOfNotice])] : []),
  ])
}

function debriefMonitorSection(model: Model, h: H, vitals: readonly VitalRow[], feed: Feed | undefined): Html {
  if (model.mode !== 'debrief' || model.latest === null || model.asOf === null) return h.empty
  const asOf = model.asOf
  if (feed === undefined) {
    const count = model.latest.readings.length
    return h.section([h.Id('debrief-monitor'), h.Class('fact-panel fact-observation'), h.DataAttribute('fact-kind', 'observation')], [
      h.div([h.Class('fact-header')], [
        h.h2([], [`Bedside monitor snapshot at ${formatExactClock(asOf)}`]),
        h.span([h.Class('fact-badge'), h.DataAttribute('fact-badge', 'observation')], ['Fact: Observation (bedside device readings)']),
      ]),
      h.p([h.Id('debrief-monitor-summary')], [`Chart holds ${count} arrived device reading${count === 1 ? '' : 's'} as of ${formatExactClock(asOf)}.`]),
    ])
  }

  const snap = recordedMonitorSnapshotAt(feed, asOf)
  const geom = snap.waveformGeometry
  const waveformChildren: Html[] =
    geom === null
      ? [h.p([h.Id('debrief-waveform-status')], ['no waveform source'])]
      : [
          h.p([h.Id('debrief-waveform-status')], [snap.waveformStatusWords]),
          h.svg(
            [
              h.Id('debrief-waveform-svg'),
              h.ViewBox(`0 0 ${geom.width} ${geom.height}`),
              h.Width(String(geom.width)),
              h.Height(String(geom.height)),
              h.Role('img'),
              h.AriaLabel(`Arterial pressure waveform as_of ${formatExactClock(asOf)}`),
            ],
            [
              h.rect([h.X('0'), h.Y('0'), h.Width(String(geom.width)), h.Height(String(geom.height)), h.Fill('#0f172a')], []),
              ...geom.gridLines.flatMap((line) => [
                h.line(
                  [
                    h.X1(String(geom.plot.left)),
                    h.Y1(line.y.toFixed(1)),
                    h.X2(String(geom.plot.left + geom.plot.width)),
                    h.Y2(line.y.toFixed(1)),
                    h.Stroke('#1e293b'),
                    h.StrokeWidth('1'),
                  ],
                  [],
                ),
                h.text(
                  [
                    h.X(String(geom.plot.left - 6)),
                    h.Y((line.y + 4).toFixed(1)),
                    h.Fill('#94a3b8'),
                    h.FontSize('11'),
                    h.TextAnchor('end'),
                  ],
                  [String(line.value)],
                ),
              ]),
              ...geom.segments.map((d) =>
                h.path(
                  [
                    h.DataAttribute('debrief-waveform', 'segment'),
                    h.D(d),
                    h.Fill('none'),
                    h.Stroke('#f43f5e'),
                    h.StrokeWidth('1.75'),
                    h.StrokeLinecap('round'),
                    h.StrokeLinejoin('round'),
                  ],
                  [],
                ),
              ),
            ],
          ),
        ]

  return h.section([h.Id('debrief-monitor'), h.Class('fact-panel fact-observation'), h.DataAttribute('fact-kind', 'observation')], [
    h.div([h.Class('fact-header')], [
      h.h2([], [`Bedside monitor strip at as_of ${formatExactClock(asOf)}`]),
      h.span([h.Class('fact-badge'), h.DataAttribute('fact-badge', 'observation')], ['Fact: Observation (bedside monitor feed)']),
    ]),
    h.table([h.Id('debrief-monitor-tiles')], [
      h.tbody(
        [],
        vitals.map((row) =>
          h.tr([h.DataAttribute('debrief-vital', row.vital)], [
            h.th([], [`${row.label} (${row.unit})`]),
            h.td([h.DataAttribute('debrief-tile', row.vital)], [snap.tileText(row)]),
          ]),
        ),
      ),
    ]),
    h.div(
      [
        h.Id('debrief-waveform'),
        h.DataAttribute('source', geom === null ? 'no source' : 'sourced'),
        h.DataAttribute('samples', String(geom?.presentCount ?? 0)),
        h.DataAttribute('segments', String(geom?.segments.length ?? 0)),
      ],
      waveformChildren,
    ),
  ])
}

function coneSvg(h: H, cone: BeliefHeadroomQuantile): Html {
  const width = 180
  const height = 22
  const pad = 10
  const lo = Math.min(cone.q05, cone.median - cone.two_step_cap_floor, 0)
  const hi = Math.max(cone.q95, cone.median + cone.two_step_cap_floor, 0)
  const span = hi - lo > 1e-12 ? hi - lo : 1
  const xOf = (v: number) => pad + ((v - lo) / span) * (width - 2 * pad)
  const x05 = xOf(Math.min(cone.q05, cone.q95))
  const x95 = xOf(Math.max(cone.q05, cone.q95))
  const xMed = xOf(cone.median)
  const xFloorLo = xOf(cone.median - cone.two_step_cap_floor)
  const xFloorHi = xOf(cone.median + cone.two_step_cap_floor)
  const xZero = xOf(0)

  return h.svg(
    [
      h.DataAttribute('cone-svg', cone.target),
      h.ViewBox(`0 0 ${width} ${height}`),
      h.Width(String(width)),
      h.Height(String(height)),
      h.Role('img'),
      h.AriaLabel(`${cone.target} 90% headroom cone`),
    ],
    [
      h.line([h.X1(String(pad)), h.Y1('11'), h.X2(String(width - pad)), h.Y2('11'), h.Stroke('#cbd5e1'), h.StrokeWidth('1.5')], []),
      h.line([h.X1(xZero.toFixed(1)), h.Y1('3'), h.X2(xZero.toFixed(1)), h.Y2('19'), h.Stroke('#94a3b8'), h.StrokeDasharray('2 2'), h.StrokeWidth('1')], []),
      h.rect(
        [
          h.X(x05.toFixed(1)),
          h.Y('5'),
          h.Width(Math.max(2, x95 - x05).toFixed(1)),
          h.Height('12'),
          h.Fill('#c7d2fe'),
          h.Stroke('#4f46e5'),
          h.StrokeWidth('1'),
        ],
        [],
      ),
      h.rect(
        [
          h.X(xFloorLo.toFixed(1)),
          h.Y('8'),
          h.Width(Math.max(1.5, xFloorHi - xFloorLo).toFixed(1)),
          h.Height('6'),
          h.Fill('#818cf8'),
        ],
        [],
      ),
      h.line([h.X1(xMed.toFixed(1)), h.Y1('3'), h.X2(xMed.toFixed(1)), h.Y2('19'), h.Stroke('#1e1b4b'), h.StrokeWidth('2')], []),
    ],
  )
}

function gainGroupView(h: H, id: string, title: string, subtitle: string, actionKind: 'passive_observation' | 'diagnostic_maneuver', items: readonly BeliefGain[]): Html {
  return h.div([h.Id(id), h.Class('belief-check-group'), h.DataAttribute('action-kind', actionKind)], [
    h.h4([], [title]),
    h.p([h.Class('belief-subnote')], [subtitle]),
    items.length === 0
      ? h.p([h.Class('belief-none')], ['None ranked.'])
      : h.ol(
          [],
          items.map((item) =>
            h.li([h.DataAttribute('check-id', item.id), h.DataAttribute('action-kind', item.action_kind)], [
              `${item.id}: ${fmtMetric(item.bits)} ± ${fmtMetric(item.se_bits)} bits, delay ${formatDuration(item.delay)}, utility ${fmtMetric(item.utility)}`,
            ]),
          ),
        ),
  ])
}

function renderActiveBelief(h: H, active: BeliefSnapshot): Html {
  const b = active.binding
  const bindingLine = `Ask ${active.askId} · bound as_of ${formatExactClock(active.asOf)} · commit ${b.engine_commit} · model ${b.model_hash.slice(0, 12)} · artifact ${b.artifact_digest.slice(0, 12)} · snapshot ${b.snapshot_digest.slice(0, 12)}`
  if (active.kind === 'refusal') {
    return h.div(
      [
        h.Id('belief-refusal'),
        h.DataAttribute('belief-state', 'refusal'),
        h.DataAttribute('belief-kind', 'refusal'),
        h.DataAttribute('reason-code', active.refusal.reason_code),
      ],
      [
        h.p([h.Id('belief-refusal-head')], [`Belief refusal: ${active.refusal.reason_code}`]),
        h.p([h.Id('belief-refusal-detail')], [active.refusal.detail]),
        h.p([h.Id('belief-binding')], [bindingLine]),
        h.p([h.Id('belief-notice')], [b.non_clinical_notice]),
      ],
    )
  }

  const variant = active.belief !== null && active.readout !== null ? 'belief+readout' : active.belief !== null ? 'belief' : 'readout'
  const cones = active.belief?.headroom_quantiles ?? []
  const attributions = active.readout?.attributions ?? []

  return h.div(
    [
      h.Id('belief-card'),
      h.DataAttribute('belief-state', 'active'),
      h.DataAttribute('belief-kind', variant),
      h.DataAttribute('provenance', active.provenance),
    ],
    [
      h.div([h.Class('belief-badges')], [
        h.span(
          [h.Id('belief-provenance'), h.Class(`provenance-badge provenance-${active.provenance}`), h.DataAttribute('provenance', active.provenance)],
          [`Provenance: ${active.provenance}`],
        ),
        h.span([h.Id('belief-claim-mode'), h.DataAttribute('claim-mode', active.claimMode)], [`Claim mode: ${active.claimMode}`]),
        h.span(
          [h.Id('belief-support'), h.DataAttribute('support-status', active.support.status)],
          [`Support: ${active.support.status} (distance ${fmtMetric(active.support.distance)}, excursions ${active.support.excursion_count}, clamped false)`],
        ),
      ]),
      h.p([h.Id('belief-binding')], [bindingLine]),
      h.p([h.Id('belief-notice')], [b.non_clinical_notice]),
      h.div([h.Id('belief-headroom-cones')], [
        h.h3([], ['Functional challenge-response headroom cones (C)']),
        active.belief === null
          ? h.p([h.Id('belief-no-cones')], ['No headroom cone (C) in readout-only message.'])
          : h.table([h.Id('belief-cones-table')], [
              h.thead([], [
                h.tr([], [
                  h.th([], ['Target']),
                  h.th([], ['q05']),
                  h.th([], ['Median']),
                  h.th([], ['q95']),
                  h.th([], ['Two-step-cap floor']),
                  h.th([], ['90% cone']),
                ]),
              ]),
              h.tbody(
                [],
                cones.map((cone) =>
                  h.tr([h.DataAttribute('headroom-target', cone.target)], [
                    h.td([], [cone.target]),
                    h.td([], [fmtMetric(cone.q05)]),
                    h.td([], [fmtMetric(cone.median)]),
                    h.td([], [fmtMetric(cone.q95)]),
                    h.td([], [`±${fmtMetric(cone.two_step_cap_floor)}`]),
                    h.td([], [coneSvg(h, cone)]),
                  ]),
                ),
              ),
            ]),
      ]),
      h.div([h.Id('belief-attributions'), h.DataAttribute('scored', 'false')], [
        h.h3([], ['Controller-margin attribution (S, unscored diagnostic)']),
        attributions.length === 0
          ? h.p([h.Id('belief-no-attributions')], ['No unscored controller-margin attribution (S) attached.'])
          : h.table([h.Id('belief-attributions-table')], [
              h.thead([], [h.tr([], [h.th([], ['Channel']), h.th([], ['Value']), h.th([], ['Unit'])])]),
              h.tbody(
                [],
                attributions.map((attr) =>
                  h.tr([h.DataAttribute('attribution-channel', attr.channel)], [
                    h.td([], [attr.channel]),
                    h.td([], [fmtMetric(attr.value)]),
                    h.td([], [attr.unit]),
                  ]),
                ),
              ),
            ]),
      ]),
      h.div([h.Id('belief-next-checks')], [
        h.h3([], ['Ranked next checks (expected information gain, read-only)']),
        active.belief === null
          ? h.p([h.Id('belief-no-checks')], ['No next-check ranking in readout-only message.'])
          : h.div([h.Class('belief-checks-split')], [
              gainGroupView(
                h,
                'belief-passive-observations',
                'Passive observations',
                'Observer-only checks (passive_observation); never change boundary inputs.',
                'passive_observation',
                active.passiveObservations,
              ),
              gainGroupView(
                h,
                'belief-diagnostic-maneuvers',
                'Diagnostic maneuvers',
                'Boundary challenge candidates (diagnostic_maneuver); ranked read-only, never dispatched from Belief.',
                'diagnostic_maneuver',
                active.diagnosticManeuvers,
              ),
            ]),
      ]),
    ],
  )
}

function beliefPanel(model: Model, h: H): Html {
  const permitted = model.mode === 'debrief' || model.allowLiveBelief
  if (!permitted || !model.beliefOpen) return h.empty
  const effectiveAsOf = model.asOf ?? model.latest?.now ?? null

  let displayBody: Html
  if (model.beliefError !== null) {
    displayBody = h.p([h.Id('belief-invalid'), h.DataAttribute('belief-state', 'invalid')], [`ng.belief/1 refused: ${model.beliefError}`])
  } else if (model.beliefSnapshots.length === 0) {
    displayBody = h.p([h.Id('belief-empty'), h.DataAttribute('belief-state', 'empty')], ['No ng.belief/1 artifact loaded.'])
  } else if (effectiveAsOf === null) {
    displayBody = h.p([h.Id('belief-waiting'), h.DataAttribute('belief-state', 'waiting')], ['Waiting for patient clock before evaluating causal as_of cutoff.'])
  } else {
    const active = activeBeliefSnapshot(model.beliefSnapshots, effectiveAsOf)
    displayBody =
      active === null
        ? h.p(
            [h.Id('belief-before-as-of'), h.DataAttribute('belief-state', 'causal-hidden')],
            [`No loaded ng.belief/1 artifact has as_of at or before ${formatExactClock(effectiveAsOf)} (future artifacts withheld).`],
          )
        : renderActiveBelief(h, active)
  }

  return h.section(
    [
      h.Id('belief-panel'),
      h.Class('fact-panel fact-belief'),
      h.DataAttribute('fact-kind', 'belief'),
      h.DataAttribute('readonly', 'true'),
    ],
    [
      h.div([h.Class('fact-header')], [
        h.h2([], ['Belief display (ng.belief/1, read-only)']),
        h.span(
          [h.Class('fact-badge'), h.DataAttribute('fact-badge', 'belief')],
          ['Fact: Belief (inferred outside engine; never writes state, observations, or chart)'],
        ),
      ]),
      h.div([h.Id('belief-loader')], [
        h.label([h.For('belief-json-input')], ['Signed ng.belief/1 JSON (belief, readout, refusal, or [belief, readout]) ']),
        h.textarea([
          h.Id('belief-json-input'),
          h.Rows(3),
          h.Value(model.beliefInput),
          h.OnInput((text) => Message.TypedBeliefJson({ text })),
        ]),
        h.div([h.Class('belief-loader-actions')], [
          h.button([h.Id('belief-load'), h.Type('button'), h.OnClick(Message.ClickedLoadBelief())], ['Load belief JSON']),
          h.button([h.Id('belief-clear'), h.Type('button'), h.OnClick(Message.ClickedClearBelief())], ['Clear belief']),
        ]),
      ]),
      h.div([h.Id('belief-display'), h.DataAttribute('readonly', 'true')], [displayBody]),
    ],
  )
}

function debriefStateSection(model: Model, h: H): Html {
  if (model.mode !== 'debrief' || model.debriefState === null || model.asOf === null) return h.empty
  if (model.debriefState.asOf > model.asOf) return h.empty
  const state = model.debriefState
  return h.section([h.Id('debrief-state'), h.Class('fact-panel fact-state'), h.DataAttribute('fact-kind', 'state')], [
    h.div([h.Class('fact-header')], [
      h.h2([], [`Debrief-only engine state at ${formatExactClock(state.asOf)}`]),
      h.span([h.Class('fact-badge'), h.DataAttribute('fact-badge', 'state')], ['Fact: State (debrief-only accepted engine state; hidden during encounter)']),
    ]),
    ...(state.seal !== undefined ? [h.p([h.Id('debrief-state-seal')], [`Seal ${state.seal}`])] : []),
    state.quantities.length === 0
      ? h.p([], ['No state quantities attached.'])
      : h.table([h.Id('debrief-state-table')], [
          h.thead([], [h.tr([], [h.th([], ['Quantity']), h.th([], ['Value']), h.th([], ['Unit'])])]),
          h.tbody(
            [],
            state.quantities.map((q) =>
              h.tr([h.DataAttribute('state-channel', q.channel)], [
                h.td([], [q.channel]),
                h.td([], [fmtMetric(q.value)]),
                h.td([], [q.unit]),
              ]),
            ),
          ),
        ]),
  ])
}

function serviceWords(model: Model): string {
  if (model.latest === null) return 'The chart service has not answered yet.'
  if (model.answering) return 'The chart service is answering.'
  const ago = model.heard === null || model.checked === null ? 0 : Math.floor((model.checked - model.heard) / 1000)
  return `The chart service is not answering. This view was current ${formatDuration(seconds(ago))} ago, at patient time ${formatClock(model.latest.now)}.`
}

function closed(h: H): Html {
  return h.div([h.Id('workspace')], [
    h.h1([], ['Clinical workspace']),
    h.p([h.Id('closed')], ['The chart is closed.']),
    h.button([h.Id('reopen'), h.Type('button'), h.OnClick(Message.ClickedReopen())], ['Reopen chart']),
  ])
}

export const makeView =
  (vitals: readonly VitalRow[], options: WorkspaceViewOptions = {}) =>
  (model: Model, h: H): Html => {
    if (model.screen === 'closed') return closed(h)
    const { latest } = model
    return h.div([h.Id('workspace'), h.DataAttribute('workspace-mode', model.mode)], [
      h.h1([], ['Clinical workspace']),
      h.button([h.Id('close'), h.Type('button'), h.OnClick(Message.ClickedClose())], ['Close chart']),
      h.p([h.Id('patient')], [latest === null ? 'Waiting for the chart service.' : `Patient ${latest.run.patient}, synthetic, from a recorded run.`]),
      h.p([h.Id('now')], [latest === null ? '' : `Patient time ${formatClock(latest.now)}`]),
      h.p([h.Id('service'), h.AriaLive('polite')], [serviceWords(model)]),
      scrubberControls(model, h),
      debriefMonitorSection(model, h, vitals, options.feed ?? options.getFeed?.()),
      beliefPanel(model, h),
      debriefStateSection(model, h),
      clinician(model, h),
      h.section([h.Id('vitals'), h.DataAttribute('fact-kind', 'chart')], [
        h.h2([], ['Flowsheet']),
        vitalForm(model, h, vitals),
        h.p([h.Id('notice'), h.AriaLive('polite')], [noticeAbout(model, 'vital')]),
        sheet(model, h, vitals),
        details(model, h, vitals),
      ]),
      h.section([h.Id('notes'), h.DataAttribute('fact-kind', 'chart')], [
        h.h2([], ['Notes']),
        noteForm(model, h, vitals),
        h.p([h.Id('note-notice'), h.AriaLive('polite')], [noticeAbout(model, 'note')]),
        noteList(model, h, vitals),
      ]),
    ])
  }

export const view = makeView(VITALS)
