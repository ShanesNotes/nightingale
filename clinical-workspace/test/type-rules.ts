import type { BeliefPosteriorMessage, BeliefSnapshot, BeliefSupport } from '../src/belief.ts'
import { entriesOfKind, type ClinicianId, type EntryId, type EntryWrite, type NewEntry, type ReadModel, type WriteId } from '../src/chart-api.ts'
import type { DeviceMessage, PatientId, Reading } from '../src/device.ts'
import type { Observation } from '../src/observation.ts'
import type { PatientTime } from '../src/time.ts'
import type { DebriefStateSnapshot } from '../src/tree.ts'

// Each rule pairs a legal line with an illegal one that differs from it in one way, so each @ts-expect-error can
// be met only by the rule it names.
declare const patient: PatientId
declare const entry: EntryId
declare const author: ClinicianId
declare const time: PatientTime
declare const reading: Reading
declare const writeId: WriteId
declare const beliefMessage: BeliefPosteriorMessage
declare const beliefSnapshot: BeliefSnapshot
declare const debriefState: DebriefStateSnapshot

export const timeFromAClock: PatientTime = time
// @ts-expect-error a bare number is not a PatientTime
export const timeFromANumber: PatientTime = 25_500_000_000_000

export const patientFromAPatient: PatientId = patient
// @ts-expect-error an entry id is not a patient id
export const patientFromAnEntry: PatientId = entry

export const signed: NewEntry = { operation: 'new entry', writeId, patient, author, kind: 'vital' as const, content: { vital: 'HR', value: 61 }, care: { kind: 'now' } }
// @ts-expect-error an entry cannot be written without an author
export const unsigned: NewEntry = { operation: 'new entry', writeId, patient, kind: 'vital' as const, content: { vital: 'HR', value: 61 }, care: { kind: 'now' } }
// @ts-expect-error an entry cannot be written without its write id
export const withoutWriteId: NewEntry = { operation: 'new entry', patient, author, kind: 'vital' as const, content: { vital: 'HR', value: 61 }, care: { kind: 'now' } }

export const heartRate: Reading = { ...reading, vital: 'HR' }
// @ts-expect-error a device message cannot carry a vital the table lacks
export const endTidal: Reading = { ...reading, vital: 'EtCO2' }

export const note: NewEntry = { operation: 'new entry', kind: 'note', content: { text: 'Synthetic note.' }, writeId, patient, author, care: { kind: 'now' } }
// @ts-expect-error a note cannot hold a vital's content
export const wrongContent: NewEntry = { ...note, content: { vital: 'HR', value: 1.25 } }
// @ts-expect-error an unregistered kind cannot be written
export const unknownKind: NewEntry = { ...note, kind: 'unregistered' }

declare const chart: ReadModel
export const noteText: string | undefined = entriesOfKind(chart, 'note')[0]?.content.text
// @ts-expect-error a typed note read has no numeric vital value
export const noteValue = entriesOfKind(chart, 'note')[0]?.content.value
// @ts-expect-error an earlier version of a typed note read has no numeric vital value
export const earlierNoteValue = entriesOfKind(chart, 'note')[0]?.earlier[0]?.content.value

export const unclampedSupport: BeliefSupport = { status: 'inside_support', distance: 0.1, excursion_count: 0, clamped: false }
// @ts-expect-error L11 refuses clamped belief support
export const clampedSupport: BeliefSupport = { status: 'inside_support', distance: 0.1, excursion_count: 0, clamped: true }

export const keptBelief: BeliefPosteriorMessage = beliefMessage
// @ts-expect-error a belief is never a chart write (SRS rule 1)
export const beliefAsChartWrite: EntryWrite = beliefMessage
// @ts-expect-error a belief is never a device message (SRS rule 1)
export const beliefAsDeviceMessage: DeviceMessage = beliefMessage
// @ts-expect-error a belief is never an observation (SRS rule 1)
export const beliefAsObservation: Observation = beliefMessage
// @ts-expect-error a belief snapshot is never debrief engine state (SRS rule 1)
export const beliefAsState: DebriefStateSnapshot = beliefSnapshot
// @ts-expect-error debrief engine state is never a belief snapshot (SRS rule 1)
export const stateAsBelief: BeliefSnapshot = debriefState
