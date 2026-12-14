"""Teacher library builder, causal snapshot cutter, and target extractor for the GP 19 slice pilot."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

from capture import ANCHOR_NS, Catalogue, CaptureError, RunData, as_double, read_table
from features import Counterfactual, early_features, response_features
from spec import SETTINGS, PostureEvent, RunSpec

DEFAULT_COMMIT = "67e37419605640279793714ad82f3d1be17d8766"
AS_OF_MS = 300_000
AS_OF_NS = AS_OF_MS * 1_000_000
WINDOW_S = 60.0
OBS_CADENCE_S = 1.0
DIAGNOSTIC_MANEUVERS = ("sit", "tilt", "stand")
POOL_ROWS = (
    "amount/right atrium/Lumen/Water",
    "amount/left ventricle/Lumen/Water",
    "amount/systemic arteries/Lumen/Water",
    "amount/central veins/Lumen/Water",
    "amount/leg veins/Lumen/Water",
    "amount/leg bed/Interstitium/Water",
)
SYMPATHETIC_ROW = "algebraic/NS/sympathetic traffic/body"
PRESSURE_ROW = "algebraic/CV/blood pressure/systemic arteries"
LENS_CHANNELS = (
    ("rate", "algebraic/CV/rate/body"),
    ("blood_pressure", "algebraic/CV/blood pressure/systemic arteries"),
    ("filtration", "algebraic/RN/filtration/glomerular bed>renal tubule"),
)


@dataclass(frozen=True)
class PilotCase:
    case_id: str
    split: str
    prefix_schedule: tuple[tuple[int, str], ...]
    challenge_ms: int
    challenge_posture: str
    end_ms: int

    @property
    def posture_at_as_of(self) -> str:
        posture = "flat"
        for at_ms, label in self.prefix_schedule:
            if at_ms <= AS_OF_MS:
                posture = label
        return posture

    @property
    def prefix_events(self) -> tuple[PostureEvent, ...]:
        return tuple(PostureEvent(at_ms, SETTINGS[label]) for at_ms, label in self.prefix_schedule)

    def prefix_spec(self, cap_ms: int = 10) -> RunSpec:
        return RunSpec(f"ng-solver cap-ms {cap_ms}", AS_OF_MS, self.prefix_events, None, "none")

    def control_spec(self, end_ms: int | None = None, cap_ms: int = 10) -> RunSpec:
        return RunSpec(f"ng-solver cap-ms {cap_ms}", end_ms or self.end_ms, self.prefix_events, None, "none")

    def challenge_spec(self, cap_ms: int = 10) -> RunSpec:
        events = self.prefix_events + (PostureEvent(self.challenge_ms, SETTINGS[self.challenge_posture]),)
        return RunSpec(f"ng-solver cap-ms {cap_ms}", self.end_ms, events, None, "none")

    def diagnostic_spec(self, maneuver: str, cap_ms: int = 10) -> RunSpec | None:
        if maneuver not in DIAGNOSTIC_MANEUVERS:
            raise ValueError(f"unsupported maneuver {maneuver!r}")
        if self.posture_at_as_of == maneuver:
            return None
        events = self.prefix_events + (PostureEvent(305_000, SETTINGS[maneuver]),)
        return RunSpec(f"ng-solver cap-ms {cap_ms}", 338_000, events, None, "none")


def build_pilot_cases() -> list[PilotCase]:
    """Builds 32 slice histories on {flat, sit, tilt, stand} with zero head-down exposure."""
    train_prefixes: tuple[tuple[tuple[int, str], ...], ...] = (
        (),
        ((10_000, "sit"),),
        ((10_000, "tilt"),),
        ((20_000, "stand"), (180_000, "flat")),
        ((15_000, "stand"), (240_000, "flat")),
        ((30_000, "stand"), (210_000, "sit")),
        ((40_000, "stand"), (250_000, "tilt")),
        ((20_000, "stand"), (275_000, "flat")),
        ((20_000, "sit"), (90_000, "stand"), (200_000, "tilt")),
        ((30_000, "tilt"), (120_000, "stand"), (260_000, "flat")),
        ((15_000, "stand"), (110_000, "sit"), (190_000, "stand"), (280_000, "flat")),
        ((45_000, "sit"), (150_000, "tilt"), (245_000, "flat")),
        ((25_000, "tilt"), (160_000, "sit")),
        ((60_000, "stand"), (160_000, "flat"), (265_000, "sit")),
        ((30_000, "sit"), (100_000, "stand"), (230_000, "sit")),
        ((20_000, "tilt"), (130_000, "stand"), (260_000, "tilt")),
        ((10_000, "stand"), (120_000, "flat"), (220_000, "tilt")),
        ((80_000, "sit"), (200_000, "flat")),
        ((50_000, "tilt"), (170_000, "stand"), (270_000, "sit")),
        ((50_000, "stand"), (140_000, "tilt"), (285_000, "flat")),
    )
    novel_prefixes: tuple[tuple[tuple[int, str], ...], ...] = (
        ((15_000, "stand"), (105_000, "tilt"), (195_000, "flat"), (260_000, "sit")),
        ((40_000, "tilt"), (110_000, "stand"), (255_000, "flat")),
        ((35_000, "sit"), (135_000, "stand"), (240_000, "tilt")),
        ((25_000, "stand"), (130_000, "flat"), (215_000, "sit"), (275_000, "flat")),
        ((15_000, "tilt"), (95_000, "sit"), (185_000, "stand"), (270_000, "tilt")),
        ((55_000, "sit"), (155_000, "stand"), (265_000, "sit")),
    )
    offgrid_defs: tuple[tuple[tuple[tuple[int, str], ...], int, str], ...] = (
        (((30_000, "stand"), (220_000, "flat")), 315_000, "stand"),
        (((40_000, "sit"), (130_000, "stand"), (250_000, "flat")), 325_000, "stand"),
        (((30_000, "tilt"), (180_000, "sit")), 345_000, "stand"),
        (((45_000, "stand"), (210_000, "flat")), 305_000, "tilt"),
        (((25_000, "tilt"), (140_000, "stand"), (260_000, "flat")), 305_000, "sit"),
        (((20_000, "stand"), (150_000, "sit"), (255_000, "flat")), 320_000, "tilt"),
    )
    cases: list[PilotCase] = []
    for idx, sched in enumerate(train_prefixes):
        cases.append(PilotCase(f"train_{idx:02d}", "train", sched, 305_000, "stand", 608_000))
    for idx, sched in enumerate(novel_prefixes):
        cases.append(PilotCase(f"novel_{idx:02d}", "heldout_novel_history", sched, 305_000, "stand", 608_000))
    for idx, (sched, change_ms, posture) in enumerate(offgrid_defs):
        cases.append(
            PilotCase(f"offgrid_{idx:02d}", "heldout_offgrid_timing", sched, change_ms, posture, change_ms + 303_000)
        )
    for case in cases:
        for _, label in case.prefix_schedule:
            if label == "head-down":
                raise ValueError("head-down is excluded from the GP 19 slice pilot")
            if label not in SETTINGS:
                raise ValueError(f"unknown posture {label!r}")
        if case.challenge_posture == "head-down" or case.challenge_posture == case.posture_at_as_of:
            raise ValueError(f"invalid challenge posture for {case.case_id}")
    return cases


def canonical_digest(obj: Any) -> str:
    payload = json.dumps(obj, sort_keys=True, separators=(",", ":"), allow_nan=False).encode("utf-8")
    return hashlib.sha256(payload).hexdigest()


def extract_causal_snapshot(
    artifact_dir: Path,
    as_of_ns: int = AS_OF_NS,
    window_s: float = WINDOW_S,
    posture_at_as_of: str = "flat",
) -> dict[str, Any]:
    """Cuts causal [as_of - window, as_of] lens rows with strict available_ns <= as_of_ns filtering."""
    if window_s < 0.0:
        raise ValueError(f"window_s must be non-negative, got {window_s}")
    catalogue = Catalogue.parse((artifact_dir / "catalogue.txt").read_text())
    rows, cols, cells = read_table(artifact_dir / "lens.npy", "Q")
    if cols != 6:
        raise CaptureError(f"lens.npy has {cols} columns, expected 6")
    cadence_ns = int(round(OBS_CADENCE_S * 1e9))
    n_steps = int(round(window_s / OBS_CADENCE_S))
    min_ns = max(0, as_of_ns - n_steps * cadence_ns)
    channel_to_key = {}
    for key, row_name in LENS_CHANNELS:
        channel_to_key[catalogue.channel(row_name)] = key
    series: dict[str, list[tuple[int, int, float]]] = {key: [] for key, _ in LENS_CHANNELS}
    raw_rows: list[list[Any]] = []
    for r in range(rows):
        base = r * 6
        ch = cells[base]
        key = channel_to_key.get(ch)
        if key is None:
            continue
        collected_ns = cells[base + 1] - ANCHOR_NS
        available_ns = cells[base + 2] - ANCHOR_NS
        status = cells[base + 3]
        if status != 0 or collected_ns > as_of_ns or available_ns > as_of_ns or collected_ns < min_ns:
            continue
        val = as_double(cells[base + 4])
        series[key].append((collected_ns, available_ns, val))
        raw_rows.append([key, collected_ns, available_ns, cells[base + 4], cells[base + 5]])
    for key in series:
        series[key].sort(key=lambda item: item[0])
    times_ns = sorted({t for entries in series.values() for t, _, _ in entries})
    grid_times_s = [round((as_of_ns - (n_steps - idx) * cadence_ns) / 1e9, 3) for idx in range(n_steps + 1)]
    aligned: dict[str, list[float]] = {key: [] for key, _ in LENS_CHANNELS}
    observed_mask: dict[str, list[float]] = {key: [] for key, _ in LENS_CHANNELS}
    for key, _ in LENS_CHANNELS:
        by_s = {round(t / 1e9, 3): v for t, _, v in series[key]}
        last = 0.0
        seen = False
        for ts in grid_times_s:
            if ts in by_s:
                last = float(by_s[ts])
                seen = True
            aligned[key].append(float(last) if seen else 0.0)
            observed_mask[key].append(1.0 if seen else 0.0)
    raw_rows.sort()
    payload = {
        "as_of_ns": as_of_ns,
        "window_s": window_s,
        "posture_at_as_of": posture_at_as_of,
        "grid_times_s": grid_times_s,
        "aligned": aligned,
        "observed_mask": observed_mask,
        "raw_count": len(raw_rows),
        "latest_collected_ns": times_ns[-1] if times_ns else None,
    }
    payload["snapshot_digest"] = canonical_digest(
        {"as_of_ns": as_of_ns, "posture_at_as_of": posture_at_as_of, "raw_rows": raw_rows}
    )
    return payload


def _value_at_or_before_ns(times_ns: tuple[int, ...], values: tuple[float, ...], target_ns: int) -> float:
    chosen = values[0]
    for t_ns, val in zip(times_ns, values):
        if t_ns <= target_ns:
            chosen = val
        else:
            break
    return float(chosen)


def _sample_pool_trajectory(run: RunData, start_s: int, end_s: int, step_s: int = 5) -> dict[str, Any]:
    edges = run.edges()
    times_s = list(range(start_s, end_s + 1, step_s))
    series: dict[str, list[float]] = {name: [] for name in POOL_ROWS}
    limbs = {name: edges.value(name) for name in POOL_ROWS}
    for t_s in times_s:
        target_ns = t_s * 1_000_000_000
        for name in POOL_ROWS:
            series[name].append(_value_at_or_before_ns(edges.times_ns, limbs[name].hi, target_ns))
    return {"times_s": times_s, "pools": series}


def _extract_s_at_as_of(ctrl_run: RunData, as_of_ns: int = AS_OF_NS) -> dict[str, float]:
    edges = ctrl_run.edges()
    pools = {}
    for name in POOL_ROWS:
        pools[name] = _value_at_or_before_ns(edges.times_ns, edges.value(name).hi, as_of_ns)
    pressure_limbs = edges.value(PRESSURE_ROW)
    pressure = _value_at_or_before_ns(edges.times_ns, pressure_limbs.hi, as_of_ns)
    symp_samples = [(t_ns, val) for _, t_ns, val in ctrl_run.samples(SYMPATHETIC_ROW) if t_ns <= as_of_ns]
    symp = float(symp_samples[-1][1]) if symp_samples else 0.0
    return {
        "leg_interstitium_water": pools["amount/leg bed/Interstitium/Water"],
        "leg_veins_water": pools["amount/leg veins/Lumen/Water"],
        "central_veins_water": pools["amount/central veins/Lumen/Water"],
        "right_atrium_water": pools["amount/right atrium/Lumen/Water"],
        "left_ventricle_water": pools["amount/left ventricle/Lumen/Water"],
        "systemic_arteries_water": pools["amount/systemic arteries/Lumen/Water"],
        "arterial_pressure": pressure,
        "sympathetic_traffic": symp,
    }


def extract_c_targets(ctrl_run: RunData, chal_run: RunData, change_s: float) -> dict[str, float]:
    feats = response_features(chal_run.beats, change_s, Counterfactual(ctrl_run.beats))
    return {
        "rate_rise": float(feats.rate_rise.value),
        "pressure_fall": float(feats.pressure_fall.value),
        "late_rate": float(feats.late_rate.value),
        "late_pressure": float(feats.late_pressure.value),
    }


def extract_diag_early(ctrl_run: RunData, diag_run: RunData | None, change_s: float = 305.0) -> dict[str, float]:
    if diag_run is None:
        return {"rate_rise": 0.0, "pressure_fall": 0.0}
    feats = early_features(diag_run.beats, change_s, Counterfactual(ctrl_run.beats))
    return {"rate_rise": float(feats[0].value), "pressure_fall": float(feats[1].value)}


def _run_driver(args: list[str]) -> list[str]:
    proc = subprocess.run(args, check=False, capture_output=True, text=True)
    if proc.returncode != 0:
        raise RuntimeError(f"driver command failed ({proc.returncode}): {' '.join(args)}\n{proc.stdout}\n{proc.stderr}")
    return [line.strip() for line in proc.stdout.splitlines() if line.strip()]


def _write_spec(path: Path, spec: RunSpec) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(spec.text())
    return path


def _parse_complete_line(line: str) -> tuple[str, Path]:
    words = line.split(" ", 2)
    if len(words) != 3 or words[0] not in {"complete", "present"}:
        raise RuntimeError(f"unexpected driver output line: {line!r}")
    return words[1], Path(words[2])


def run_single_case(
    case: PilotCase,
    driver: Path,
    root: Path,
    source_commit: str,
    run_half_cap: bool,
) -> dict[str, Any]:
    t0 = time.monotonic()
    specs_dir = root / "specs" / case.case_id
    ckpts_dir = root / "checkpoints" / case.case_id
    runs_dir = root / "runs" / case.case_id
    specs_dir.mkdir(parents=True, exist_ok=True)
    runs_dir.mkdir(parents=True, exist_ok=True)

    bundle_h = ckpts_dir / "cap10"
    prefix_spec_path = _write_spec(specs_dir / "prefix_cap10.txt", case.prefix_spec(10))
    if not (bundle_h / "bundle.txt").is_file():
        _run_driver(
            [
                str(driver),
                "checkpoint",
                str(prefix_spec_path),
                "--at-ms",
                str(AS_OF_MS),
                "--out",
                str(bundle_h),
                "--lens",
                "arena",
                "--source-commit",
                source_commit,
            ]
        )

    branch_specs: list[tuple[str, Path]] = []
    ctrl_spec = _write_spec(specs_dir / "ctrl_cap10.txt", case.control_spec(cap_ms=10))
    chal_spec = _write_spec(specs_dir / "chal_cap10.txt", case.challenge_spec(cap_ms=10))
    branch_specs.append(("ctrl", ctrl_spec))
    branch_specs.append(("chal", chal_spec))
    diag_names: dict[str, str | None] = {}
    for m in DIAGNOSTIC_MANEUVERS:
        dspec = case.diagnostic_spec(m, cap_ms=10)
        if dspec is None:
            diag_names[m] = None
        else:
            dpath = _write_spec(specs_dir / f"diag_{m}_cap10.txt", dspec)
            diag_names[m] = m
            branch_specs.append((f"diag_{m}", dpath))

    out_h = runs_dir / "cap10"
    lines = _run_driver(
        [
            str(driver),
            "branch",
            "--from",
            str(bundle_h),
            "--out",
            str(out_h),
            "--lens",
            "arena",
            "--source-commit",
            source_commit,
        ]
        + [str(p) for _, p in branch_specs]
    )
    if len(lines) != len(branch_specs):
        raise RuntimeError(f"{case.case_id}: expected {len(branch_specs)} branch outputs, got {len(lines)}")
    paths_h = {tag: _parse_complete_line(line)[1] for (tag, _), line in zip(branch_specs, lines)}

    ctrl_run = RunData.open(paths_h["ctrl"])
    chal_run = RunData.open(paths_h["chal"])
    snapshot = extract_causal_snapshot(bundle_h, as_of_ns=AS_OF_NS, window_s=WINDOW_S, posture_at_as_of=case.posture_at_as_of)
    snapshot_from_ctrl = extract_causal_snapshot(
        paths_h["ctrl"], as_of_ns=AS_OF_NS, window_s=WINDOW_S, posture_at_as_of=case.posture_at_as_of
    )
    if snapshot["snapshot_digest"] != snapshot_from_ctrl["snapshot_digest"]:
        raise RuntimeError(f"{case.case_id}: snapshot digest mismatch between bundle and control branch")

    c_targets = extract_c_targets(ctrl_run, chal_run, case.challenge_ms / 1000.0)
    s_at_300 = _extract_s_at_as_of(ctrl_run, AS_OF_NS)
    diag_targets = {}
    for m in DIAGNOSTIC_MANEUVERS:
        if diag_names[m] is None:
            diag_targets[m] = {"rate_rise": 0.0, "pressure_fall": 0.0}
        else:
            diag_targets[m] = extract_diag_early(ctrl_run, RunData.open(paths_h[f"diag_{m}"]), 305.0)

    floor_entry = None
    if run_half_cap:
        bundle_h2 = ckpts_dir / "cap5"
        prefix_h2 = _write_spec(specs_dir / "prefix_cap5.txt", case.prefix_spec(5))
        if not (bundle_h2 / "bundle.txt").is_file():
            _run_driver(
                [
                    str(driver),
                    "checkpoint",
                    str(prefix_h2),
                    "--at-ms",
                    str(AS_OF_MS),
                    "--out",
                    str(bundle_h2),
                    "--lens",
                    "arena",
                    "--source-commit",
                    source_commit,
                ]
            )
        ctrl_h2 = _write_spec(specs_dir / "ctrl_cap5.txt", case.control_spec(cap_ms=5))
        chal_h2 = _write_spec(specs_dir / "chal_cap5.txt", case.challenge_spec(cap_ms=5))
        lines_h2 = _run_driver(
            [
                str(driver),
                "branch",
                "--from",
                str(bundle_h2),
                "--out",
                str(runs_dir / "cap5"),
                "--lens",
                "arena",
                "--source-commit",
                source_commit,
                str(ctrl_h2),
                str(chal_h2),
            ]
        )
        ctrl_run_h2 = RunData.open(_parse_complete_line(lines_h2[0])[1])
        chal_run_h2 = RunData.open(_parse_complete_line(lines_h2[1])[1])
        c_h2 = extract_c_targets(ctrl_run_h2, chal_run_h2, case.challenge_ms / 1000.0)
        floor_entry = {
            "c_cap5": c_h2,
            "abs_diff": {k: abs(c_targets[k] - c_h2[k]) for k in c_targets},
        }

    end_s = case.end_ms // 1000
    traj_ctrl = _sample_pool_trajectory(ctrl_run, 300, end_s, step_s=5)
    traj_chal = _sample_pool_trajectory(chal_run, 300, end_s, step_s=5)
    return {
        "case_id": case.case_id,
        "split": case.split,
        "prefix_schedule": [list(item) for item in case.prefix_schedule],
        "posture_at_as_of": case.posture_at_as_of,
        "challenge_ms": case.challenge_ms,
        "challenge_posture": case.challenge_posture,
        "end_ms": case.end_ms,
        "bundle_dir": str(bundle_h),
        "ctrl_dir": str(paths_h["ctrl"]),
        "chal_dir": str(paths_h["chal"]),
        "ctrl_seal_300": bundle_h.joinpath("bundle.txt").read_text(),
        "snapshot": snapshot,
        "c_targets": c_targets,
        "s_targets": s_at_300,
        "diag_targets": diag_targets,
        "trajectories": {"ctrl": traj_ctrl, "chal": traj_chal},
        "two_step_cap": floor_entry,
        "wall_s": round(time.monotonic() - t0, 3),
    }


def branch_train_checkpoints_for_challenges(
    dataset: dict[str, Any],
    driver: Path,
    root: Path,
    retrieval_pairs: list[tuple[str, str]],
    source_commit: str,
) -> dict[str, dict[str, float]]:
    """Branches retrieved train checkpoints on heldout challenge specs when checkpoint replay applies."""
    cases_by_id = {rec["case_id"]: rec for rec in dataset["cases"]}
    eval_dir = root / "retrieval_branches"
    eval_dir.mkdir(parents=True, exist_ok=True)
    out: dict[str, dict[str, float]] = {}
    for target_id, train_id in retrieval_pairs:
        tgt = cases_by_id[target_id]
        src = cases_by_id[train_id]
        bundle = Path(src["bundle_dir"])
        prefix = tuple(PostureEvent(ms, SETTINGS[lbl]) for ms, lbl in src["prefix_schedule"])
        ctrl_spec = RunSpec("ng-solver cap-ms 10", tgt["end_ms"], prefix, None, "none")
        chal_spec = RunSpec(
            "ng-solver cap-ms 10",
            tgt["end_ms"],
            prefix + (PostureEvent(tgt["challenge_ms"], SETTINGS[tgt["challenge_posture"]]),),
            None,
            "none",
        )
        pair_dir = eval_dir / f"{target_id}__from__{train_id}"
        pair_dir.mkdir(parents=True, exist_ok=True)
        c_p = _write_spec(pair_dir / "ctrl.txt", ctrl_spec)
        h_p = _write_spec(pair_dir / "chal.txt", chal_spec)
        lines = _run_driver(
            [
                str(driver),
                "branch",
                "--from",
                str(bundle),
                "--out",
                str(pair_dir / "out"),
                "--lens",
                "arena",
                "--source-commit",
                source_commit,
                str(c_p),
                str(h_p),
            ]
        )
        ctrl_r = RunData.open(_parse_complete_line(lines[0])[1])
        chal_r = RunData.open(_parse_complete_line(lines[1])[1])
        out[target_id] = extract_c_targets(ctrl_r, chal_r, tgt["challenge_ms"] / 1000.0)
    return out


def generate_dataset(out_dir: Path, driver: Path, workers: int, source_commit: str) -> Path:
    cases = build_pilot_cases()
    out_dir.mkdir(parents=True, exist_ok=True)
    records_by_id: dict[str, dict[str, Any]] = {}
    with ThreadPoolExecutor(max_workers=workers) as pool:
        futures = {
            pool.submit(
                run_single_case,
                case,
                driver,
                out_dir,
                source_commit,
                case.split != "train",
            ): case
            for case in cases
        }
        for fut in as_completed(futures):
            case = futures[fut]
            rec = fut.result()
            records_by_id[case.case_id] = rec
            print(
                f"[gp19] {case.case_id} ({case.split}) done in {rec['wall_s']}s "
                f"rate_rise={rec['c_targets']['rate_rise']:.4f} pfall={rec['c_targets']['pressure_fall']:.4f}",
                flush=True,
            )
    ordered = [records_by_id[c.case_id] for c in cases]
    dataset = {
        "schema_version": 1,
        "source_commit": source_commit,
        "as_of_ns": AS_OF_NS,
        "window_s": WINDOW_S,
        "postures": ["flat", "sit", "tilt", "stand"],
        "cases": ordered,
    }
    dataset_path = out_dir / "dataset.json"
    dataset_bytes = json.dumps(dataset, indent=2, sort_keys=True).encode("utf-8")
    dataset_path.write_bytes(dataset_bytes)
    sha_path = out_dir / "dataset.sha256"
    sha_path.write_text(f"{hashlib.sha256(dataset_bytes).hexdigest()}  dataset.json\n")
    return dataset_path


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Generate or inspect GP 19 slice pilot dataset")
    sub = parser.add_subparsers(dest="cmd", required=True)
    gen = sub.add_parser("generate")
    gen.add_argument("--out", type=Path, required=True)
    gen.add_argument("--driver", type=Path, required=True)
    gen.add_argument("--workers", type=int, default=3)
    gen.add_argument("--source-commit", default=os.environ.get("GP19_SOURCE_COMMIT", DEFAULT_COMMIT))
    args = parser.parse_args(argv)
    if args.cmd == "generate":
        path = generate_dataset(args.out, args.driver, args.workers, args.source_commit)
        print(f"wrote {path} ({path.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
