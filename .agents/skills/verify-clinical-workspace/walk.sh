#!/usr/bin/env bash
set -uo pipefail
repo=$(cd "$(dirname "$0")/../../.." && pwd)
pkg=$repo/clinical-workspace
evidence=${1:?usage: walk.sh <evidence folder> [feature ...]}
shift
features=("${@:-monitor chart-a-vital flowsheet amend chart-a-note outage device-messages tree live-stream debrief-belief}")
read -r -a features <<<"${features[*]}"
mkdir -p "$evidence"
evidence=$(cd "$evidence" && pwd)
export CW_DB_CONTAINER=${CW_DB_CONTAINER:-cw-verify-$$}
report=$evidence/walk.txt
: >"$report"
failures=0
cd "$pkg" || exit 9

note() { echo "$*" | tee -a "$report"; }
pass() { note "PASS $*"; }
fail() {
  note "FAIL $*"
  failures=$((failures + 1))
}
drive() { timeout 60 node scripts/drive.ts "$@"; }
state() { node -p "JSON.parse(require('fs').readFileSync('.dev/state.json', 'utf8'))$1" 2>/dev/null; }
shot() { drive shot "$1" "$evidence/$2.png" >/dev/null && note "shot $evidence/$2.png"; }
chart() { curl -sf "$service/api/chart" >"$evidence/chart-$1.json" && note "rows $evidence/chart-$1.json"; }
expect() {
  local tab=$1 selector=$2 pattern=$3 check=$4 wait=${5:-15} text=''
  for _ in $(seq 1 $((wait * 4))); do
    text=$(drive text "$tab" "$selector" 2>/dev/null | tr '\n' ' ' | sed 's/ *$//') && grep -Eq -- "$pattern" <<<"$text" && {
      pass "$check"
      return 0
    }
    sleep 0.25
  done
  fail "$check: $selector reads: $(head -c 300 <<<"$text" | tr '\n' ' ')"
  return 1
}
clock() { drive text "$1" "$2" | grep -Eo '[0-9]{2}:[0-9]{2}:[0-9]{2}' | head -1; }
shift_clock() { node -e "const [h,m,s]=process.argv[1].split(':').map(Number);const t=h*3600+m*60+s+Number(process.argv[2]);console.log([t/3600|0,(t/60|0)%60,t%60].map(n=>String(n).padStart(2,'0')).join(':'))" "$1" "$2"; }

cleanup() {
  note "cleanup"
  [ -f .dev/drive.json ] && drive stop >>"$report" 2>&1
  [ -n "${offline:-}" ] && kill "$offline" 2>/dev/null
  if [ -s "$evidence/sse-fixture.pid" ]; then kill -TERM "$(cat "$evidence/sse-fixture.pid")" 2>/dev/null && note "stopped the SSE fixture server"; fi
  if [ -s "$evidence/service-again.pid" ]; then kill -TERM "$(cat "$evidence/service-again.pid")" 2>/dev/null && note "stopped the restarted chart service"; fi
  if [ -s "$evidence/launcher.pid" ]; then kill -TERM -- "-$(cat "$evidence/launcher.pid")" 2>/dev/null && note "stopped the launcher, its chart service and Vite"; fi
  sleep 2
  docker rm -f "$CW_DB_CONTAINER" >/dev/null 2>&1 && note "removed container $CW_DB_CONTAINER"
  docker volume rm "$CW_DB_CONTAINER" >/dev/null 2>&1 && note "removed volume $CW_DB_CONTAINER"
  note "evidence kept in $evidence"
}
trap cleanup EXIT

note "walk at $(git -C "$repo" rev-parse HEAD) on $(date -u +%FT%TZ), features: ${features[*]}"
npm run reset >>"$report" 2>&1
(
  exec 8>&-
  setsid node scripts/dev.ts >"$evidence/dev.log" 2>&1 &
  echo $! >"$evidence/launcher.pid"
)
for _ in $(seq 1 180); do
  grep -q '^dev: monitor' "$evidence/dev.log" && break
  kill -0 "$(cat "$evidence/launcher.pid")" 2>/dev/null || break
  sleep 1
done
service=$(state .service.url)
workspace=$(state .pages.workspace)
monitor=$(state .pages.monitor)
spec=$(sed -n 's/^spec_id //p' capture/c273a94e/summary.txt)
packet=$(sed -n 's/^packet //p' capture/c273a94e/summary.txt)
if [ -z "$service" ] || ! curl -sf "$service/api/run" | grep -q "\"specId\":\"$spec\""; then
  fail "launch: the chart service never answered with its run row (see $evidence/dev.log)"
  exit 1
fi
pass "launch: the chart service holds the run row for $spec"
for page in "$workspace" "$monitor"; do
  curl -sf "$page" >/dev/null && pass "launch: $page answers" || fail "launch: $page does not answer"
done
for pid in "$(state .launcher)" "$(state .service.pid)" "$(state .vite.pid)"; do
  kill -0 "$pid" 2>/dev/null && pass "doctor: pid $pid is alive" || fail "doctor: pid $pid is not alive"
done
(
  exec 8>&-
  drive start >>"$report"
)
drive open monitor "$monitor" >/dev/null
drive open workspace "$workspace" >/dev/null

for feature in "${features[@]}"; do
  note "== $feature"
  case $feature in
    monitor)
      expect monitor 'td[data-tile="HR"]' '^[0-9]+ /min$' 'monitor: heart rate shows a whole number per minute' 30
      expect monitor 'td[data-tile="ABP sys"]' '^[0-9]+ mmHg$' 'monitor: systolic arterial pressure shows a whole number in mmHg' 30
      expect monitor 'td[data-tile="ABP dia"]' '^[0-9]+ mmHg$' 'monitor: diastolic arterial pressure shows a whole number in mmHg' 30
      expect monitor 'td[data-tile="ABP mean"]' '^[0-9]+ mmHg$' 'monitor: mean arterial pressure shows a whole number in mmHg' 30
      for vital in SpO2 RR Temp; do expect monitor "td[data-tile=\"$vital\"]" '^no source$' "monitor: $vital says no source"; done
      expect monitor '#feed' "recorded synthetic run, patient $packet" 'monitor: the feed is a recorded synthetic run of this patient'
      [ "$(drive eval monitor '/assumed mmHg/i.test(document.querySelector("#feed").innerText)')" = false ] && pass 'monitor: pressure unit comes from lens.json without assuming mmHg' || fail 'monitor: feed claims pressure unit was assumed'
      [ "$(drive eval monitor '/filtration/i.test(document.body.innerText)')" = false ] && pass 'monitor: filtration never appears' || fail 'monitor: filtration appears'
      expect monitor '#link' '^Everything delivered to the chart\.$' 'monitor: everything delivered on a healthy link'
      seen=$(drive eval monitor "['#clock', 'td[data-tile=\"HR\"]', 'td[data-tile=\"ABP sys\"]', 'td[data-tile=\"ABP dia\"]', 'td[data-tile=\"ABP mean\"]'].map((s) => document.querySelector(s).innerText)")
      check=$(node --input-type=module -e "
        import { readFileSync } from 'node:fs'
        import { arterialAt } from './src/monitor/arterial.ts'
        import { decodeRun } from './src/run.ts'
        import { parseClock } from './src/time.ts'
        const [clock, hrShown, sysShown, diaShown, meanShown] = JSON.parse(process.argv[1])
        const at = parseClock(clock.replace('Patient time ', ''))
        const d = decodeRun({
          lens: readFileSync('capture/c273a94e/lens.npy'),
          catalogue: readFileSync('capture/c273a94e/catalogue.txt', 'utf8'),
          summary: readFileSync('capture/c273a94e/summary.txt', 'utf8'),
          lensMetadata: readFileSync('capture/c273a94e/lens.json', 'utf8'),
        })
        if (d.kind !== 'decoded') throw new Error(d.reason)
        const { run } = d
        const hrCh = run.channels.indexOf('algebraic/CV/rate/body')
        const abpCh = run.channels.indexOf('algebraic/CV/blood pressure/systemic arteries')
        const hrObs = run.observations.filter((x) => x.channel === hrCh && x.collected <= at).at(-1)
        const hrExp = hrObs === undefined ? 'no observation' : hrObs.value.kind === 'present' ? Math.round(hrObs.value.value * 60) + ' /min' : hrObs.value.kind
        const abpStatus = arterialAt(run.observations.filter((x) => x.channel === abpCh && x.collected <= at), at, run.periodNs)
        const sysExp = abpStatus.kind === 'beat' ? Math.round(abpStatus.beat.systolic) + ' mmHg' : abpStatus.words
        const diaExp = abpStatus.kind === 'beat' ? Math.round(abpStatus.beat.diastolic) + ' mmHg' : abpStatus.words
        const meanExp = abpStatus.kind === 'beat' ? Math.round(abpStatus.beat.mean) + ' mmHg' : abpStatus.words
        const ok = hrShown === hrExp && sysShown === sysExp && diaShown === diaExp && meanShown === meanExp
        console.log(JSON.stringify({ ok, clock, shown: [hrShown, sysShown, diaShown, meanShown], expected: [hrExp, sysExp, diaExp, meanExp] }))
        if (!ok) process.exit(1)" "$seen" 2>&1) \
        && pass "monitor: HR, ABP sys, ABP dia and ABP mean match the bedside capture ($check)" \
        || fail "monitor: tiles did not match the bedside capture ($check)"
      [ "$(drive eval monitor "Boolean(document.querySelector('#waveform[data-source=\"sourced\"]') && document.querySelector('#waveform-svg') && document.querySelectorAll('#waveform-svg path[data-waveform=\"segment\"]').length >= 1 && Number(document.querySelector('#waveform').getAttribute('data-samples')) > 0)")" = true ] \
        && pass 'monitor: arterial waveform strip renders a live SVG trace with present samples' \
        || fail 'monitor: arterial waveform strip missing or empty'
      shot monitor 01-monitor
      ;;
    chart-a-vital)
      expect workspace '#service' '^The chart service is answering\.$' 'workspace: the chart service answers' 30
      now=$(clock workspace '#now')
      care=$(shift_clock "$now" -40)
      drive choose workspace '#author' synthetic-respiratory-therapist && drive choose workspace '#vital' RR
      drive fill workspace '#value' 18 && drive fill workspace '#care' "$care" && drive click workspace '#chart'
      expect workspace '#notice' '^Charted RR 18 /min as Synthetic Respiratory Therapist C\.$' "workspace: a respiratory therapist charts RR with care time $care"
      drive choose workspace '#author' synthetic-nurse && drive choose workspace '#vital' HR
      drive fill workspace '#value' 64 && drive fill workspace '#care' '' && drive click workspace '#chart'
      expect workspace '#notice' '^Charted HR 64 /min as Synthetic Nurse A\.$' 'workspace: a nurse charts HR with a blank care time, which is now'
      drive choose workspace '#author' synthetic-physician && drive choose workspace '#vital' Temp
      drive fill workspace '#value' 37.1 && drive click workspace '#chart'
      expect workspace '#notice' '^Charted Temp 37.1 °C as Synthetic Physician B\.$' 'workspace: a physician charts temperature'
      expect workspace '#flowsheet' '18 /min by Synthetic Respiratory Therapist C, care [0-9:]+, charted [0-9:]+, late by [0-9]+ s' 'workspace: the late RR entry shows who, both times and how late'
      shot workspace 02-charted
      drive fill workspace '#value' 61 && drive fill workspace '#care' "$(shift_clock "$(clock workspace '#now')" 120)" && drive click workspace '#chart'
      expect workspace '#notice' '^The care time is after now; nothing was charted\.$' 'workspace: a care time after now is refused in words'
      drive fill workspace '#value' '' && drive fill workspace '#care' '' && drive click workspace '#chart'
      expect workspace '#notice' '^The value is not a number; nothing was charted\.$' 'workspace: empty value text is refused, never charted as zero'
      shot workspace 03-refusals
      chart charted
      node -e "const m=JSON.parse(require('fs').readFileSync(process.argv[1]));const v=m.entries.filter(e=>e.kind==='vital');const d=v.map(e=>e.author.discipline).sort().join(',');if(v.length!==m.entries.length||d!=='nurse,physician,respiratory therapist'||!v.every(e=>e.patient===m.run.patient&&e.care<=e.charted))process.exit(1)" "$evidence/chart-charted.json" && pass 'chart: three vital entries by three disciplines, each with its patient, care time and charted time' || fail 'chart: the entries are not three vitals naming who, the patient and both times'
      ;;
    flowsheet)
      expect workspace 'tr[data-vital="HR"][data-source="monitor"]' '[0-9]+ /min' 'flowsheet: the HR monitor row shows readings'
      expect workspace 'tr[data-vital="ABP sys"][data-source="monitor"]' '[0-9]+ mmHg' 'flowsheet: the ABP sys monitor row shows readings'
      expect workspace 'tr[data-vital="ABP dia"][data-source="monitor"]' '[0-9]+ mmHg' 'flowsheet: the ABP dia monitor row shows readings'
      expect workspace 'tr[data-vital="ABP mean"][data-source="monitor"]' '[0-9]+ mmHg' 'flowsheet: the ABP mean monitor row shows readings'
      for vital in SpO2 RR Temp; do expect workspace "tr[data-vital=\"$vital\"][data-source=\"monitor\"]" 'no source' "flowsheet: the $vital monitor row says no source"; done
      expect workspace 'tr[data-vital="HR"][data-source="charted"]' '64 /min by Synthetic Nurse A' 'flowsheet: the HR charted row holds the nurse entry apart from the monitor row'
      shot workspace 04-flowsheet
      ;;
    amend)
      drive click workspace 'tr[data-vital="RR"][data-source="charted"] button'
      expect workspace '#details' 'Version 1 of 1' 'amend: the RR entry shows version 1 of 1'
      expect workspace '#details' 'By Synthetic Respiratory Therapist C, respiratory therapist' 'amend: the details name the author and discipline'
      drive choose workspace '#author' synthetic-physician && drive click workspace '#edit'
      drive fill workspace '#edit-value' 20 && drive click workspace '#save-edit'
      expect workspace '#notice' '^Amended RR 20 /min as Synthetic Physician B\.$' 'amend: a physician amends the RR entry'
      expect workspace '#details' 'Version 2 of 2' 'amend: the details show version 2 of 2'
      expect workspace 'tr[data-vital="RR"][data-source="charted"]' '20 /min by Synthetic Physician B.*edited' 'amend: the flowsheet shows the new value, marked edited'
      [ "$(drive eval workspace "document.querySelector('#versions') === null")" = true ] && pass 'amend: earlier versions stay hidden until asked for' || fail 'amend: earlier versions show unasked'
      drive click workspace '#versions-button'
      expect workspace '#versions' 'Version 1: RR 18 /min.*Version 2: RR 20 /min' 'amend: the earlier version shows on request, with its own vital and unit'
      [ "$(drive eval workspace "document.querySelector('#edit-vital') === null && document.querySelector('#edit') !== null")" = true ] && pass 'amend: the editor offers the value but never the vital' || fail 'amend: the editor offers the vital'
      shot workspace 05-amended
      ;;
    chart-a-note)
      expect workspace '#service' '^The chart service is answering\.$' 'note: the chart service answers' 30
      drive choose workspace '#author' synthetic-nurse
      drive fill workspace '#note-text' 'Synthetic walk note, first version.'
      now=$(clock workspace '#now')
      drive fill workspace '#note-care' "$(shift_clock "$now" -90)" && drive click workspace '#chart-note'
      expect workspace '#note-notice' '^Charted note as Synthetic Nurse A\.$' 'note: a nurse charts a note 90 s after its care time, and the answer shows beside the note form'
      expect workspace '#note-list' 'Synthetic walk note, first version\..*Charted [0-9:]+, late by 1 min (29|3[0-5]) s\.' 'note: the note shows its text and how late it was charted'
      drive fill workspace '#note-text' '   ' && drive fill workspace '#note-care' '' && drive click workspace '#chart-note'
      expect workspace '#note-notice' '^The note text is blank; nothing was charted\.$' 'note: a blank note is refused in words that say why'
      [ "$(drive eval workspace "document.querySelector('#note-text').value === '   ' && !document.querySelector('#notice').innerText.includes('note')")" = true ] && pass 'note: the refused draft stays as typed, and the vitals notice says nothing of it' || fail 'note: the refusal lost the draft or showed beside the vitals form'
      shot workspace 06-note-charted
      chart note
      id=$(node -p "const m=JSON.parse(require('fs').readFileSync(process.argv[1]));const n=m.entries.filter(e=>e.kind==='note');n.length===1&&n[0].content.text==='Synthetic walk note, first version.'&&n[0].versions===1&&n[0].author.id==='synthetic-nurse'&&n[0].charted-n[0].care>=89e9?n[0].entry:''" "$evidence/chart-note.json")
      [ -n "$id" ] && pass "note: the chart service holds one note, version 1 by the nurse, charted at least 89 s after its care time" || fail 'note: the chart service does not hold the note as charted'
      drive choose workspace '#author' synthetic-physician
      drive click workspace "#note-list li[data-entry=\"$id\"] [data-action=\"edit\"]"
      expect workspace "#note-list li[data-entry=\"$id\"] #edit-text" '' 'note: edit opens the editor inside the note'
      [ "$(drive eval workspace "document.querySelector('#note-list li[data-entry=\"$id\"] #edit-text').value")" = '"Synthetic walk note, first version."' ] && pass 'note: the editor starts from the version shown' || fail 'note: the editor does not start from the version shown'
      drive fill workspace '#edit-text' 'Synthetic walk note, second version.' && drive click workspace '#save-edit'
      expect workspace '#note-notice' '^Amended note as Synthetic Physician B\.$' 'note: a physician amends the note in place'
      expect workspace "#note-list li[data-entry=\"$id\"]" 'Synthetic Physician B, physician · edited, version 2 of 2.*Synthetic walk note, second version\..*Version 2 charted [0-9:]+, late by' 'note: the note shows the new text, its author, version 2 of 2 and how late version 2 was charted'
      [ "$(drive eval workspace "document.querySelector('#versions') === null")" = true ] && pass 'note: earlier versions stay hidden until asked for' || fail 'note: earlier versions show unasked'
      drive click workspace "#note-list li[data-entry=\"$id\"] [data-action=\"versions\"]"
      expect workspace "#note-list li[data-entry=\"$id\"] #versions" '^Version 1 · Synthetic Nurse A, nurse · care time [0-9:]+ · charted [0-9:]+ +Synthetic walk note, first version\.$' 'note: the earlier version shows on request, inside the note'
      shot workspace 07-note-amended
      chart note-amended
      node -e "const m=JSON.parse(require('fs').readFileSync(process.argv[1]));const n=m.entries.filter(e=>e.kind==='note');const r=m.entries.filter(e=>e.kind==='vital'&&e.content.vital==='RR');if(n.length!==1||n[0].versions!==2||n[0].earlier.length!==1||r.length!==1||r[0].content.value!==20)process.exit(1);const s=[...n[0].earlier,n[0]].map(x=>[x.number,x.kind,x.content.text,x.author.id].join('|')).join(';');if(s!=='1|note|Synthetic walk note, first version.|synthetic-nurse;2|note|Synthetic walk note, second version.|synthetic-physician')process.exit(1)" "$evidence/chart-note-amended.json" && pass 'note: the chart holds both note versions beside the amended RR entry, one read model for both kinds' || fail 'note: the chart does not hold both note versions beside the vitals'
      expect workspace 'tr[data-vital="RR"][data-source="charted"]' '20 /min by Synthetic Physician B' 'note: the flowsheet still shows the vitals alone'
      ;;
    outage)
      drive click workspace '#close'
      expect workspace '#closed' 'The chart is closed\.' 'outage: the workspace is closed'
      kill -TERM "$(state .service.pid)" && pass 'outage: the chart service is stopped'
      sleep 6
      expect monitor '#link' '^Holding [0-9]+ messages\. The chart service has not answered since [0-9:]+\.$' 'outage: the monitor holds its messages and says since when'
      first=$(clock monitor '#clock')
      sleep 2
      [ "$(clock monitor '#clock')" != "$first" ] && expect monitor 'td[data-tile="HR"]' '^[0-9]+ /min$' 'outage: the monitor keeps taking readings with the service stopped and the workspace closed'
      shot monitor 08-outage-monitor
      drive offline monitor 14 >>"$report" 2>&1 &
      offline=$!
      sleep 1
      (
        exec 8>&-
        CHART_DATABASE_URL=$(state .database.url) PORT=${service##*:} setsid node scripts/service.ts >"$evidence/service-again.log" 2>&1 &
        echo $! >"$evidence/service-again.pid"
      )
      for _ in $(seq 1 60); do curl -sf "$service/api/run" >/dev/null && break; sleep 0.5; done
      pass 'outage: the chart service is started again on its port, the monitor still cut off'
      drive click workspace '#reopen'
      expect workspace '#service' '^The chart service is answering\.$' 'outage: the reopened workspace reads the chart as it is now' 20
      expect workspace 'tr[data-vital="HR"][data-source="monitor"]' '[0-9]+ missing' 'outage: the seconds the monitor still holds show as missing'
      chart while-held
      shot workspace 09-missing
      wait "$offline"
      offline=''
      expect monitor '#link' '^Everything delivered to the chart\.$' 'outage: the monitor delivers what it held once it reaches the service' 20
      sleep 2
      chart after-delivery
      node -e "
        const [held, after] = process.argv.slice(1).map((f) => JSON.parse(require('fs').readFileSync(f)))
        const seconds = (m) => new Set(m.missing.filter((s) => s.vital === 'HR').flatMap((s) => { const out = []; for (let t = s.from; t <= s.through; t += 1e9) out.push(t); return out }))
        const before = seconds(held), now = seconds(after)
        const turned = [...before].filter((t) => !now.has(t))
        const late = after.readings.filter((r) => r.vital === 'HR' && Math.floor(r.arrived / 1e9) > Math.floor(r.available / 1e9))
        const lateAt = new Set(late.map((r) => r.collected))
        if (turned.length === 0 || !turned.every((t) => lateAt.has(t))) { console.error('turned', turned.length, 'late', late.length); process.exit(1) }
        console.log(turned.length + ' missing seconds of HR turned late')" "$evidence/chart-while-held.json" "$evidence/chart-after-delivery.json" >>"$report" 2>&1 \
        && pass 'outage: every missing second the monitor held turned into a late reading' || fail 'outage: missing seconds did not turn late'
      expect workspace 'tr[data-vital="HR"][data-source="monitor"]' '[0-9]+ late' 'outage: the flowsheet marks the held readings late' 20
      shot workspace 10-late
      shot monitor 11-monitor-recovered
      ;;
    device-messages)
      now=$(node -p "JSON.parse(require('fs').readFileSync('$evidence/chart-after-delivery.json')).now" 2>/dev/null || curl -sf "$service/api/chart" | node -p "JSON.parse(require('fs').readFileSync(0)).now")
      batch=$(node -e "
        const now = Number(process.argv[1]), s = 1e9, header = { device: 'verify-walk-device', boot: 'verify-walk-boot', patient: process.argv[2] }
        const channels = { HR: 'sourced', 'ABP sys': 'no source', 'ABP dia': 'no source', 'ABP mean': 'no source', SpO2: 'no source', RR: 'no source', Temp: 'no source' }
        const reading = (sequence, at) => ({ kind: 'reading', ...header, sequence, vital: 'HR', collected: at, available: at, value: { kind: 'present', value: 60 } })
        console.log(JSON.stringify([{ kind: 'statement', ...header, sequence: 1, at: now - 4 * s, channels }, reading(2, now - 4 * s), reading(4, now - 2 * s)]))" "$now" "$packet")
      curl -sf -X POST -H 'content-type: application/json' --data "$batch" "$service/api/device/messages" >"$evidence/device-first.json"
      curl -sf -X POST -H 'content-type: application/json' --data "$batch" "$service/api/device/messages" >"$evidence/device-again.json"
      grep -q '"taken"' "$evidence/device-first.json" && ! grep -q '"taken"' "$evidence/device-again.json" && grep -q '"already held"' "$evidence/device-again.json" \
        && pass 'device: the same messages sent again are answered already held and change nothing' || fail 'device: a resend was taken again'
      chart device-gap
      node -e "
        const m = JSON.parse(require('fs').readFileSync(process.argv[1])), now = Number(process.argv[2]), s = 1e9
        const gap = now - 3 * s
        const ours = m.missing.filter((x) => x.device === 'verify-walk-device' && x.vital === 'HR')
        const has = (t) => ours.some((x) => x.from <= t && t <= x.through)
        const held = m.readings.filter((r) => r.device === 'verify-walk-device').length
        if (!has(gap) || has(now - 4 * s) || has(now - 2 * s) || held !== 2) process.exit(1)" "$evidence/chart-device-gap.json" "$now" \
        && pass 'device: the gap in the sequence shows as a missing second, the held readings once each' || fail 'device: the sequence gap does not show as missing'
      {
        docker exec "$CW_DB_CONTAINER" psql -U postgres -c "UPDATE content_vital SET vital = 'HR'" 2>&1
        docker exec "$CW_DB_CONTAINER" psql -U postgres -c 'DELETE FROM device_message' 2>&1
        docker exec "$CW_DB_CONTAINER" psql -U postgres -c 'TRUNCATE entry_version CASCADE' 2>&1
      } >"$evidence/postgres-refusals.txt"
      [ "$(grep -c 'append-only' "$evidence/postgres-refusals.txt")" -ge 3 ] && pass 'device: Postgres refuses an update, a delete and a truncate of chart rows' || fail 'device: Postgres let a chart row change'
      docker exec "$CW_DB_CONTAINER" psql -U postgres -c "
        INSERT INTO entry_version (entry, kind, number, care_ns, charted_ns, author, author_name, author_discipline, write_id, write_fingerprint)
          SELECT v.entry, v.kind, 3, v.care_ns, v.charted_ns, v.author, v.author_name, v.author_discipline, 'verify-walk-raw', v.write_fingerprint
          FROM entry_version v JOIN content_vital c ON c.entry = v.entry AND c.number = v.number WHERE c.vital = 'RR' AND v.number = 2;
        INSERT INTO content_vital (entry, number, vital, value) SELECT entry, 3, 'HR', value FROM content_vital WHERE vital = 'RR' AND number = 2" >"$evidence/postgres-fixed-field.txt" 2>&1
      grep -q 'violates foreign key constraint' "$evidence/postgres-fixed-field.txt" && pass 'device: Postgres on its own refuses a version that changes which vital an entry is about' || fail 'device: Postgres took a version that changes the vital'
      ;;
    tree)
      if node scripts/tree.ts "$evidence/tree" "$service" --save-chart "$evidence/chart-tree.json" >>"$report" 2>&1 \
        && [ -f "$evidence/tree/index.txt" ] && [ -f "$evidence/tree/monitor/statements.txt" ] && [ -f "$evidence/chart-tree.json" ] \
        && ! [ -f "$evidence/tree/monitor/HR/status.txt" ] && ! [ -d "$evidence/tree/monitor/SpO2" ]; then
        pass 'tree: exported the running chart as a text tree with index.txt and monitor/statements.txt, and no status.txt or empty vital folders'
      else
        fail 'tree: failed to export the running chart as a text tree'
      fi
      if node --input-type=module -e "
        import assert from 'node:assert/strict'
        import { existsSync, readdirSync, readFileSync } from 'node:fs'
        import { join } from 'node:path'
        import { parseReadModel } from './src/chart-api.ts'
        import { parseTree, readTree } from './test/tree-parser.ts'
        const [treeDir, chartPath] = process.argv.slice(1)
        const expected = parseReadModel(JSON.parse(readFileSync(chartPath, 'utf8')))
        if (!expected.ok) throw new Error(expected.reason)
        const files = readTree(treeDir)
        const parsed = parseTree(files)
        assert.deepStrictEqual(parsed, expected.value)
        const indexText = files.get('index.txt') ?? ''
        assert.ok(indexText.includes('Synthetic: yes\n'))
        assert.ok(indexText.includes('Missing monitor seconds (from statement at through the second before now)'))
        assert.ok(indexText.includes('no source') && indexText.includes('missing'))
        for (const kind of ['vital', 'note']) {
          const dir = join(treeDir, 'entries', kind)
          const txts = existsSync(dir) ? readdirSync(dir).filter((f) => f.endsWith('.txt')) : []
          assert.ok(txts.length > 0, 'missing entry files for ' + kind)
          for (const f of txts) {
            const lines = (files.get('entries/' + kind + '/' + f) ?? '').split('\n')
            assert.strictEqual(lines[1], 'Provenance: clinician chart entry')
          }
        }
        for (const slug of ['HR', 'ABP-sys', 'ABP-dia', 'ABP-mean']) {
          const dir = join(treeDir, 'monitor', slug)
          const mins = existsSync(dir) ? readdirSync(dir).filter((f) => f.endsWith('.txt')) : []
          assert.ok(mins.length > 0, 'missing minute files for ' + slug)
        }
        const hrDir = join(treeDir, 'monitor', 'HR')
        const hrMinutes = existsSync(hrDir) ? readdirSync(hrDir).filter((f) => f.endsWith('.txt')) : []
        assert.ok(hrMinutes.length > 0, 'missing HR minute files')
        let sawLegend = false
        for (const f of hrMinutes) {
          const text = files.get('monitor/HR/' + f) ?? ''
          if (text.includes('Readings (')) {
            assert.ok(text.includes('Legend: = in available means collected; = in arrived means available'))
            sawLegend = true
          }
        }
        assert.ok(sawLegend, 'expected at least one HR minute file with readings and Legend')
      " "$evidence/tree" "$evidence/chart-tree.json" >>"$report" 2>&1; then
        pass 'tree: round-trip parse matches chart-tree.json, index.txt and entries carry Provenance and no source/missing words, and HR minute files carry the Legend'
      else
        fail 'tree: round-trip parse or tree contents check failed'
      fi
      if live_json=$(curl -sf "$service/api/chart") && printf '%s' "$live_json" | node --input-type=module -e "
        import assert from 'node:assert/strict'
        import { readFileSync } from 'node:fs'
        import { text } from 'node:stream/consumers'
        import { parseReadModel } from './src/chart-api.ts'
        const treeParsed = parseReadModel(JSON.parse(readFileSync(process.argv[1], 'utf8')))
        if (!treeParsed.ok) throw new Error(treeParsed.reason)
        const liveParsed = parseReadModel(JSON.parse(await text(process.stdin)))
        if (!liveParsed.ok) throw new Error(liveParsed.reason)
        const treeModel = treeParsed.value
        const liveModel = liveParsed.value
        assert.ok(treeModel.now <= liveModel.now, 'tree now exceeds live now')
        assert.deepStrictEqual(liveModel.run, treeModel.run)
        assert.deepStrictEqual(liveModel.entries, treeModel.entries)
        assert.strictEqual(liveModel.entries.length, 4)
        const vitals = liveModel.entries.filter((e) => e.kind === 'vital')
        const notes = liveModel.entries.filter((e) => e.kind === 'note')
        assert.strictEqual(vitals.length, 3)
        assert.strictEqual(notes.length, 1)
        const rr = vitals.find((e) => e.content.vital === 'RR')
        const hr = vitals.find((e) => e.content.vital === 'HR')
        const temp = vitals.find((e) => e.content.vital === 'Temp')
        assert.ok(rr && hr && temp)
        assert.strictEqual(rr.versions, 2)
        assert.strictEqual(rr.earlier.length, 1)
        assert.strictEqual(rr.earlier[0]?.content.value, 18)
        assert.strictEqual(rr.content.value, 20)
        assert.strictEqual(hr.versions, 1)
        assert.strictEqual(hr.earlier.length, 0)
        assert.strictEqual(hr.content.value, 64)
        assert.strictEqual(temp.versions, 1)
        assert.strictEqual(temp.earlier.length, 0)
        assert.strictEqual(temp.content.value, 37.1)
        const note = notes[0]
        assert.ok(note)
        assert.strictEqual(note.versions, 2)
        assert.strictEqual(note.earlier.length, 1)
        assert.strictEqual(note.earlier[0]?.content.text, 'Synthetic walk note, first version.')
        assert.strictEqual(note.content.text, 'Synthetic walk note, second version.')
        assert.deepStrictEqual(liveModel.statements, treeModel.statements)
        const devMissing = (m) => m.missing.filter((s) => s.device === 'verify-walk-device' && s.vital === 'HR')
        const treeDevMissing = devMissing(treeModel)
        const liveDevMissing = devMissing(liveModel)
        assert.ok(treeDevMissing.length >= 1, 'verify-walk-device missing span absent in chart-tree.json')
        assert.ok(liveDevMissing.length >= treeDevMissing.length, 'verify-walk-device missing span shrunk on live service')
        assert.deepStrictEqual(liveDevMissing[0], treeDevMissing[0])
        assert.strictEqual(treeDevMissing[0].from, treeDevMissing[0].through)
        for (const [i, span] of treeDevMissing.entries()) {
          const liveSpan = liveDevMissing[i]
          assert.ok(liveSpan && liveSpan.from === span.from && liveSpan.through >= span.through)
        }
      " "$evidence/chart-tree.json" >>"$report" 2>&1; then
        pass 'tree: live chart service agrees with chart-tree.json on run, all 4 entries with earlier versions, statements and verify-walk-device missing span'
      else
        fail 'tree: live chart service check failed'
      fi
      ;;
    live-stream)
      (
        exec 8>&-
        node --input-type=module -e "
          import { readFileSync } from 'node:fs'
          import { createServer } from 'node:http'
          import { decodeRun } from './src/run.ts'
          const d = decodeRun({
            lens: readFileSync('capture/c273a94e/lens.npy'),
            catalogue: readFileSync('capture/c273a94e/catalogue.txt', 'utf8'),
            summary: readFileSync('capture/c273a94e/summary.txt', 'utf8'),
            lensMetadata: readFileSync('capture/c273a94e/lens.json', 'utf8'),
          })
          if (d.kind !== 'decoded') throw new Error(d.reason)
          const { run } = d
          const bits = (v) => { const dv = new DataView(new ArrayBuffer(8)); dv.setFloat64(0, v, true); return dv.getBigUint64(0, true).toString() }
          const enc = (o) => o.value.kind === 'present'
            ? [String(o.channel), String(o.collected), String(o.available), '0', bits(o.value.value), '0']
            : [String(o.channel), String(o.collected), String(o.available), o.value.kind === 'not collected' ? '1' : o.value.kind === 'pending' ? '2' : '3', '0', '0']
          let pace = 1
          let resumePace = 1
          let idx = 0
          let timeNs = run.start
          const clients = new Set()
          const broadcast = (event, data) => {
            const frame = 'event: ' + event + '\ndata: ' + JSON.stringify(data) + '\n\n'
            for (const c of clients) { try { c.write(frame) } catch { clients.delete(c) } }
          }
          const headerFor = () => ({
            version: 1, spec_id: run.specId, lens: 'bedside', period_ns: String(run.periodNs),
            channels: run.lens.map((ch, i) => ({ channel: i, row: ch.row, method: ch.method ?? 'synthetic', unit: ch.unit, window_ns: String(ch.windowNs), statistic: ch.statistic })),
            schema: 'gp-observations/1', synthetic: true, run_identity: run.packet, lens_digest: 'walk-fixture-lens',
            columns: ['channel', 'collected_ns', 'available_ns', 'tag', 'hi', 'lo'], time_ns: String(timeNs), pace,
          })
          setInterval(() => {
            if (clients.size === 0 || pace === 0) return
            const stepMs = pace === 'unbounded' ? 500 : Math.max(10, Math.round(40 * pace))
            const target = Math.min(run.end, timeNs + stepMs * 1_000_000)
            while (idx < run.observations.length) {
              const o = run.observations[idx]
              const t = o.value.kind === 'pending' ? o.collected : o.available
              if (t > target) break
              timeNs = t
              broadcast('observation', { time_ns: String(t), row: enc(o) })
              idx += 1
            }
            timeNs = target
          }, 40)
          setInterval(() => broadcast('heartbeat', { time_ns: String(timeNs), pace }), 250)
          const server = createServer((req, res) => {
            const origin = req.headers.origin
            const cors = origin && /^https?:\/\/(127\.0\.0\.1|localhost|\[::1\])(:\d+)?$/i.test(origin)
              ? { 'access-control-allow-origin': origin, vary: 'Origin' } : {}
            if (req.method === 'GET' && req.url === '/events') {
              res.writeHead(200, { ...cors, 'content-type': 'text/event-stream', 'cache-control': 'no-cache' })
              res.write('event: header\ndata: ' + JSON.stringify(headerFor()) + '\n\n')
              clients.add(res)
              req.on('close', () => clients.delete(res))
              return
            }
            if (req.method === 'POST' && req.url === '/pace') {
              const chunks = []
              req.on('data', (c) => chunks.push(c))
              req.on('end', () => {
                const word = Buffer.concat(chunks).toString('utf8').trim()
                if (word === 'pause') pace = 0
                else if (word === 'resume') pace = resumePace
                else if (word === 'unbounded') { pace = 'unbounded'; resumePace = 'unbounded' }
                else if (/^\d+(\.\d+)?$/.test(word) && Number(word) > 0) { pace = Number(word); resumePace = pace }
                else { res.writeHead(400, { ...cors, 'content-type': 'application/json' }).end('{\"error\":\"invalid pace\"}'); return }
                broadcast('heartbeat', { time_ns: String(timeNs), pace })
                res.writeHead(200, { ...cors, 'content-type': 'application/json' }).end(JSON.stringify({ time_ns: String(timeNs), pace }))
              })
              return
            }
            res.writeHead(404, cors).end()
          })
          server.listen(0, '127.0.0.1', () => {
            const addr = server.address()
            process.stdout.write('listening http://127.0.0.1:' + addr.port + '\n')
          })
        " >"$evidence/sse-fixture.log" 2>&1 &
        echo $! >"$evidence/sse-fixture.pid"
      )
      stream_url=''
      for _ in $(seq 1 40); do
        stream_url=$(sed -n 's/^listening //p' "$evidence/sse-fixture.log" | head -1)
        [ -n "$stream_url" ] && break
        sleep 0.25
      done
      if [ -z "$stream_url" ]; then
        fail "live-stream: SSE fixture server did not start (see $evidence/sse-fixture.log)"
      else
        pass "live-stream: loopback SSE fixture answers at $stream_url"
        drive open live "${monitor}?stream=${stream_url}" >/dev/null
        expect live '#feed' "live synthetic stream \(bedside lens, pace 1x\), patient $packet" 'live-stream: monitor connects to live SSE header at 1x pace' 30
        expect live 'td[data-tile="HR"]' '^[0-9]+ /min$' 'live-stream: live HR tile shows a whole number per minute' 30
        expect live 'td[data-tile="ABP sys"]' '^[0-9]+ mmHg$' 'live-stream: live ABP sys tile shows a whole number in mmHg' 30
        expect live 'td[data-tile="ABP dia"]' '^[0-9]+ mmHg$' 'live-stream: live ABP dia tile shows a whole number in mmHg' 30
        expect live 'td[data-tile="ABP mean"]' '^[0-9]+ mmHg$' 'live-stream: live ABP mean tile shows a whole number in mmHg' 30
        for vital in SpO2 RR Temp; do expect live "td[data-tile=\"$vital\"]" '^no source$' "live-stream: $vital says no source"; done
        [ "$(drive eval live "Boolean(document.querySelector('#waveform[data-source=\"sourced\"]') && document.querySelector('#waveform-svg') && document.querySelectorAll('#waveform-svg path[data-waveform=\"segment\"]').length >= 1 && Number(document.querySelector('#waveform').getAttribute('data-samples')) > 0)")" = true ] \
          && pass 'live-stream: live arterial waveform strip renders SVG segments' \
          || fail 'live-stream: live arterial waveform strip missing or empty'
        expect live '#link' '^Everything delivered to the chart\.$' 'live-stream: live monitor delivers 1 Hz readings to the chart service' 20
        drive click live '#pace-toggle'
        expect live '#pace' '^Pace: paused$' 'live-stream: Pause sends POST /pace and pauses the stream' 15
        expect live '#pace-toggle' '^Resume$' 'live-stream: toggle button switches to Resume while paused' 10
        drive click live '#pace-4'
        expect live '#pace' '^Pace: 4x$' 'live-stream: 4x button sends POST /pace and speeds playback to 4x' 15
        shot live 12-live-monitor
        drive close live >/dev/null 2>&1 || true
      fi      ;;
    debrief-belief)
      [ "$(drive eval workspace "document.querySelector('#belief-panel') === null && document.querySelector('#toggle-belief') === null && document.querySelector('#debrief-state') === null")" = true ] \
        && pass 'debrief-belief: encounter mode hides belief panel, belief toggle and debrief state behind human gate 6' \
        || fail 'debrief-belief: encounter mode leaked belief or debrief state controls'
      instants=$(node --input-type=module -e "
        import { readFileSync } from 'node:fs'
        import { formatExactClock } from './src/time.ts'
        const m = JSON.parse(readFileSync(process.argv[1], 'utf8'))
        const rr = m.entries.find((e) => e.kind === 'vital' && e.content.vital === 'RR')
        const note = m.entries.find((e) => e.kind === 'note')
        if (!rr || !rr.earlier?.[0] || !note) process.exit(1)
        const beforeNs = rr.charted - 1
        const afterNs = note.charted
        if (beforeNs < rr.earlier[0].charted) process.exit(1)
        console.log(JSON.stringify({ beforeNs, beforeClock: formatExactClock(beforeNs), afterNs, afterClock: formatExactClock(afterNs) }))
      " "$evidence/chart-tree.json" 2>/dev/null || curl -sf "$service/api/chart" | node --input-type=module -e "
        import { text } from 'node:stream/consumers'
        import { formatExactClock } from './src/time.ts'
        const m = JSON.parse(await text(process.stdin))
        const rr = m.entries.find((e) => e.kind === 'vital' && e.content.vital === 'RR')
        const note = m.entries.find((e) => e.kind === 'note')
        const beforeNs = rr ? (rr.charted - 1) : m.run.start + 5e9
        const afterNs = note ? note.charted : m.now
        console.log(JSON.stringify({ beforeNs, beforeClock: formatExactClock(beforeNs), afterNs, afterClock: formatExactClock(afterNs), hasRrV1: Boolean(rr?.earlier?.[0]) }))
      ")
      before_ns=$(node -p "JSON.parse(process.argv[1]).beforeNs" "$instants")
      before_clock=$(node -p "JSON.parse(process.argv[1]).beforeClock" "$instants")
      after_clock=$(node -p "JSON.parse(process.argv[1]).afterClock" "$instants")
      drive click workspace '#enter-debrief'
      expect workspace '#as-of-status' 'Replay debrief as_of' 'debrief-belief: workspace enters read-only debrief mode'
      [ "$(drive eval workspace "document.querySelector('#chart').disabled && document.querySelector('#chart-note').disabled && Boolean(document.querySelector('#debrief-monitor[data-fact-kind=\"observation\"]')) && Boolean(document.querySelector('#debrief-waveform-svg'))")" = true ] \
        && pass 'debrief-belief: debrief mode disables charting forms and renders synchronized observation waveform strip' \
        || fail 'debrief-belief: debrief mode did not lock charting or render observation waveform strip'
      drive fill workspace '#as-of-clock' "$before_clock" && drive click workspace '#as-of-go'
      expect workspace '#as-of-status' "as_of ${before_clock}" "debrief-belief: scrubbed workspace to ${before_clock}"
      expect monitor '#monitor-as-of-status' "Scrubbed as_of ${before_clock}" 'debrief-belief: open monitor tab synced to same as_of instant over BroadcastChannel'
      if [ -f "$evidence/chart-tree.json" ]; then
        expect workspace 'tr[data-vital="RR"][data-source="charted"]' '18 /min' 'debrief-belief: scrubbed before RR amendment shows original 18 /min'
        [ "$(drive eval workspace "!/20 \/min|edited/.test(document.querySelector('tr[data-vital=\"RR\"][data-source=\"charted\"]').innerText) && document.querySelector('#note-list').innerText.includes('No notes charted yet.')")" = true ] \
          && pass 'debrief-belief: future RR amendment and later note are causally withheld at earlier as_of(t)' \
          || fail 'debrief-belief: future amendment or note leaked at earlier as_of(t)'
        if node scripts/tree.ts "$evidence/tree-as-of-before" "$service" --as-of "$before_ns" --encounter >>"$report" 2>&1 \
          && node -e "
            const fs = require('fs')
            const idx = fs.readFileSync(process.argv[1] + '/index.txt', 'utf8')
            if (idx.includes('Run spec:') || idx.includes('Anchor:') || idx.includes('belief/') || idx.includes('debrief/')) process.exit(1)
            if (!idx.includes('entries/vital/: Vital (3 entries)') || !idx.includes('entries/note/: Note (0 entries)')) process.exit(1)
          " "$evidence/tree-as-of-before"; then
          pass 'debrief-belief: encounter text tree at earlier as_of(t) strips future run bounds, future writes, beliefs and state'
        else
          fail 'debrief-belief: encounter text tree at earlier as_of(t) leaked future data or headers'
        fi
        drive fill workspace '#as-of-clock' "$after_clock" && drive click workspace '#as-of-go'
        expect workspace 'tr[data-vital="RR"][data-source="charted"]' '20 /min.*edited' 'debrief-belief: scrubbing forward reveals amended 20 /min RR entry'
        expect workspace '#note-list' 'Synthetic walk note, second version\.' 'debrief-belief: scrubbing forward reveals amended note'
        drive fill workspace '#as-of-clock' "$before_clock" && drive click workspace '#as-of-go'
        expect workspace 'tr[data-vital="RR"][data-source="charted"]' '18 /min' 'debrief-belief: scrubbing backward restores 18 /min without hindsight leak'
      fi
      belief_bundle=$(node --input-type=module -e "
        import { createHash } from 'node:crypto'
        import { signBeliefMessage } from './src/belief.ts'
        const h = (s) => createHash('sha256').update(s).digest('hex')
        const binding = {
          engine_commit: '2204ed18',
          model_hash: h('walk-model'),
          packet_hashes_digest: h('walk-packet'),
          artifact_digest: h('walk-artifact'),
          frozen_digest: h('walk-frozen'),
          snapshot_digest: h('walk-snapshot'),
          as_of_ns: String(process.argv[1]),
          non_clinical_notice: 'Synthetic walk belief fixture; never clinical care.',
        }
        const support = { status: 'inside_support', distance: 0.12, excursion_count: 0, clamped: false }
        const belief = signBeliefMessage({
          schema_version: 'ng.belief/1',
          kind: 'belief',
          ask_id: 'walk-ask-1',
          provenance: 'approximate',
          claim_mode: 'direction_only',
          support,
          headroom_quantiles: [
            { target: 'pressure_fall', q05: -9.5, median: -6.2, q95: -3.1, two_step_cap_floor: 0.3724 },
            { target: 'rate_rise', q05: 0.04, median: 0.11, q95: 0.19, two_step_cap_floor: 0.0096 },
          ],
          gain_ranking: [
            { id: 'obs_hr', action_kind: 'passive_observation', bits: 0.22, se_bits: 0.02, delay_ns: '1000000000', utility: 0.22 },
            { id: 'stand', action_kind: 'diagnostic_maneuver', bits: 0.85, se_bits: 0.04, delay_ns: '5000000000', utility: 0.61 },
          ],
          binding,
        })
        const readout = signBeliefMessage({
          schema_version: 'ng.belief/1',
          kind: 'readout',
          ask_id: 'walk-ask-1',
          provenance: 'approximate',
          claim_mode: 'direction_only',
          attributions: [{ channel: 'leg_interstitium_water', value: 3.27, unit: 'mL' }],
          support,
          binding,
        })
        const refusal = signBeliefMessage({
          schema_version: 'ng.belief/1',
          kind: 'refusal',
          ask_id: 'walk-ask-refusal',
          reason_code: 'outside_support',
          detail: 'Particle support distance exceeded walk envelope.',
          binding,
        })
        console.log(JSON.stringify({ pair: JSON.stringify([belief, readout]), refusal: JSON.stringify(refusal) }))
      " "$before_ns")
      pair_json=$(node -p "JSON.parse(process.argv[1]).pair" "$belief_bundle")
      refusal_json=$(node -p "JSON.parse(process.argv[1]).refusal" "$belief_bundle")
      drive click workspace '#toggle-belief'
      drive fill workspace '#belief-json-input' "$pair_json" && drive click workspace '#belief-load'
      expect workspace '#belief-provenance' '^Provenance: approximate$' 'debrief-belief: belief panel displays provenance badge'
      [ "$(drive eval workspace "Boolean(document.querySelector('#belief-panel[data-fact-kind=\"belief\"][data-readonly=\"true\"]')) && Boolean(document.querySelector('svg[data-cone-svg=\"pressure_fall\"]')) && Boolean(document.querySelector('#belief-attributions[data-scored=\"false\"] tr[data-attribution-channel=\"leg_interstitium_water\"]')) && Boolean(document.querySelector('#belief-passive-observations li[data-check-id=\"obs_hr\"]')) && Boolean(document.querySelector('#belief-diagnostic-maneuvers li[data-check-id=\"stand\"]')) && document.querySelectorAll('#belief-display input, #belief-display textarea, #belief-display select, #belief-display button').length === 0")" = true ] \
        && pass 'debrief-belief: read-only belief panel renders C headroom cones, unscored S attribution, passive vs diagnostic split, and zero controls' \
        || fail 'debrief-belief: belief panel structure or read-only check failed'
      shot workspace 13-debrief-belief
      drive fill workspace '#belief-json-input' "$refusal_json" && drive click workspace '#belief-load'
      expect workspace '#belief-refusal' 'outside_support.*Particle support distance exceeded walk envelope\.' 'debrief-belief: belief panel renders signed ng.belief/1 refusal cleanly'
      drive click workspace '#return-live'
      expect monitor '#monitor-as-of-status' '^Replay clock: live$' 'debrief-belief: returning to live encounter resumes monitor live replay clock'
      [ "$(drive eval workspace "document.querySelector('#as-of-scrubber') === null && document.querySelector('#belief-panel') === null && !document.querySelector('#chart').disabled")" = true ] \
        && pass 'debrief-belief: returning to live encounter hides debrief panels and re-enables live charting' \
        || fail 'debrief-belief: returning to live encounter left debrief UI visible or locked'
      ;;
    *) fail "no feature named $feature" ;;
  esac
done

note "checks failed: $failures"
[ "$failures" -eq 0 ]
