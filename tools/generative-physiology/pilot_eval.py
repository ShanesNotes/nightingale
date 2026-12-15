"""Pure-stdlib 2x2 attribution metrics, Rust RK4 spec/runner, EIG selector, and ng.belief/1 messages."""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import random
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

from capture import read_table
from pilot_library import branch_train_checkpoints_for_challenges
from belief import (
    derive_inference_key,
    sign_artifact_manifest,
    sign_message,
    validate_artifact_manifest,
    validate_message,
)

SCHEMA_VERSION = "ng.belief/1"

C_FIELDS = ("rate_rise", "pressure_fall", "late_rate", "late_pressure")
S_FIELDS = (
    "leg_interstitium_water",
    "leg_veins_water",
    "central_veins_water",
    "sympathetic_traffic",
    "arterial_pressure",
)
POOL_NAMES = (
    "right_atrium",
    "left_ventricle",
    "systemic_arteries",
    "central_veins",
    "leg_veins",
    "leg_interstitium",
    "rest_of_body",
)
POOL_TOTAL_WATER = 8000.0
REACTION_EDGES = (
    (3, 0),
    (0, 3),
    (0, 6),
    (6, 0),
    (6, 1),
    (1, 6),
    (1, 2),
    (2, 1),
    (2, 4),
    (4, 2),
    (4, 5),
    (5, 4),
    (4, 3),
    (3, 4),
    (2, 6),
    (6, 2),
    (6, 3),
    (3, 6),
)
N_MEMORIES = 4
N_TRAITS = 1
N_DRIVES = 3
POSTURE_DRIVES = {
    "flat": (0.0, 0.0, 0.0),
    "tilt": (0.5, 0.5, 0.0),
    "sit": (1.0, 0.5, 0.0),
    "stand": (1.0, 1.0, 1.0),
}
DIAG_ACTIONS = ("passive_observation", "sit", "tilt", "stand")


def split_pool_initial(pools6: list[float]) -> list[float]:
    if len(pools6) != 6:
        raise ValueError(f"expected 6 slice pools, got {len(pools6)}")
    rest = POOL_TOTAL_WATER - math.fsum(pools6)
    if rest <= 500.0:
        raise ValueError(f"rest_of_body water collapsed to {rest}")
    return [*pools6, float(rest)]


def softplus_alg(x: float) -> float:
    return 0.5 * (x + math.sqrt(x * x + 1.0))


def tanh_alg(x: float) -> float:
    return x / math.sqrt(1.0 + x * x)


def _format_pairs_f64(pairs: list[tuple[int, float]]) -> str:
    filtered = [(idx, val) for idx, val in pairs if abs(val) > 0.0]
    if not filtered:
        return "none"
    return " ".join(f"{idx}:{val:.15g}" for idx, val in filtered)


def write_stoich_spec(
    kernel_params: dict[str, Any],
    drive: tuple[float, float, float],
    particles: list[tuple[list[float], list[float], list[float]]],
    until_ns: int,
    dt_ns: int = 1_000_000_000,
    max_halvings: int = 8,
) -> str:
    """Renders canonical gp-stoich-rk4 1 text for fp64 batch rollout execution."""
    lines = [
        "gp-stoich-rk4 1",
        f"dims {len(POOL_NAMES)} {N_MEMORIES} {N_TRAITS} {N_DRIVES}",
        f"dt_ns {dt_ns}",
        f"until_ns {until_ns}",
        f"max_halvings {max_halvings}",
        "drive " + " ".join(f"{v:.15g}" for v in drive),
        "support " + " ".join(f"{v:.15g}" for v in kernel_params["support_min"]) + " | " + " ".join(
            f"{v:.15g}" for v in kernel_params["support_max"]
        ),
    ]
    for idx, (src, dst) in enumerate(REACTION_EDGES):
        rxn = kernel_params["reactions"][idx]
        stoich = f"{src}:-1 {dst}:1"
        donor = f"{src}:{rxn['km']:.15g}"
        wp = _format_pairs_f64(list(enumerate(rxn["w_pool"])))
        wm = _format_pairs_f64(list(enumerate(rxn["w_mem"])))
        wt = _format_pairs_f64(list(enumerate(rxn["w_trait"])))
        wd = _format_pairs_f64(list(enumerate(rxn["w_drive"])))
        lines.append(
            f"reaction {stoich} | {donor} | {rxn['base_rate']:.15g} {rxn['bias']:.15g} | {wp} | {wm} | {wt} | {wd}"
        )
    for m_idx in range(N_MEMORIES):
        mlaw = kernel_params["memories"][m_idx]
        wp = _format_pairs_f64(list(enumerate(mlaw["w_pool"])))
        wm = _format_pairs_f64(list(enumerate(mlaw["w_mem"])))
        wt = _format_pairs_f64(list(enumerate(mlaw["w_trait"])))
        wd = _format_pairs_f64(list(enumerate(mlaw["w_drive"])))
        lines.append(f"memory {m_idx} {mlaw['decay']:.15g} {mlaw['bias']:.15g} | {wp} | {wm} | {wt} | {wd}")
    for z0, m0, traits in particles:
        lines.append(
            "particle "
            + " ".join(f"{v:.15g}" for v in z0)
            + " | "
            + " ".join(f"{v:.15g}" for v in m0)
            + " | "
            + " ".join(f"{v:.15g}" for v in traits)
        )
    return "\n".join(lines) + "\n"


def _read_f64_npy(path: Path) -> list[list[float]]:
    rows, cols, cells = read_table(path, "d")
    return [[float(cells[r * cols + c]) for c in range(cols)] for r in range(rows)]


def run_rust_rk4_batch(
    driver: Path,
    spec_text: str,
    out_dir: Path | None = None,
) -> dict[str, Any]:
    with tempfile.TemporaryDirectory(prefix="gp19-rk4-") as tmp:
        tmp_dir = Path(tmp)
        spec_path = tmp_dir / "spec.txt"
        spec_path.write_text(spec_text)
        target_out = out_dir if out_dir is not None else (tmp_dir / "out")
        proc = subprocess.run(
            [str(driver), "rollout", "--spec", str(spec_path), "--out", str(target_out)],
            check=False,
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            raise RuntimeError(f"gp-driver rollout failed ({proc.returncode}): {proc.stderr or proc.stdout}")
        meta = json.loads(proc.stdout.strip().splitlines()[-1])
        states = _read_f64_npy(target_out / "states.npy")
        memories = _read_f64_npy(target_out / "memories.npy")
        meta["states"] = states
        meta["memories"] = memories
        return meta


def rollout_c_via_rust(
    driver: Path,
    kernel_params: dict[str, Any],
    particles_z300: list[list[float]],
    particles_m300: list[list[float]],
    particles_traits: list[list[float]],
    posture_ctrl: str,
    posture_chal: str,
    change_ms: int,
    as_of_ms: int = 300_000,
    noise_seed_key: str | None = None,
) -> dict[str, Any]:
    """Propagates particles under control vs challenge via unbroken Rust fp64 RK4 and applies linear C_t readout."""
    n_p = len(particles_z300)
    for p_idx, pools in enumerate(particles_z300):
        if any((not math.isfinite(v) or v <= 0.0) for v in pools):
            raise ValueError(f"particle {p_idx} has non-positive or non-finite pool before rollout")
    ctrl_drive = POSTURE_DRIVES[posture_ctrl]
    chal_drive = POSTURE_DRIVES[posture_chal]
    wait_ns = max(0, (change_ms - as_of_ms) * 1_000_000)
    p_init = [(particles_z300[i], particles_m300[i], particles_traits[i]) for i in range(n_p)]
    if wait_ns > 0:
        pre = run_rust_rk4_batch(driver, write_stoich_spec(kernel_params, ctrl_drive, p_init, wait_ns))
        p_change = [(pre["states"][i], pre["memories"][i], particles_traits[i]) for i in range(n_p)]
    else:
        p_change = p_init

    early_ns = 15_000_000_000
    late_ns = 270_000_000_000
    ctrl_early = run_rust_rk4_batch(driver, write_stoich_spec(kernel_params, ctrl_drive, p_change, early_ns))
    chal_early = run_rust_rk4_batch(driver, write_stoich_spec(kernel_params, chal_drive, p_change, early_ns))
    ctrl_late = run_rust_rk4_batch(driver, write_stoich_spec(kernel_params, ctrl_drive, p_change, late_ns))
    chal_late = run_rust_rk4_batch(driver, write_stoich_spec(kernel_params, chal_drive, p_change, late_ns))

    for meta in (ctrl_early, chal_early, ctrl_late, chal_late):
        if not meta.get("batch_bit_parity", False):
            raise RuntimeError("gp-driver rollout violated batch_bit_parity")
        if meta.get("max_ledger_ratio", 99.0) > 1.0:
            raise RuntimeError(f"gp-driver rollout ledger ratio {meta['max_ledger_ratio']} > 1.0")

    readout = kernel_params["c_readout"]
    weights = readout["weights"]
    bias = readout["bias"]
    scale = readout["feature_scale"]
    fmean = readout.get("feature_mean", [0.0] * len(scale))
    res_std = readout.get("residual_std", [0.0] * len(C_FIELDS))
    rng = random.Random(int(noise_seed_key[:16], 16)) if noise_seed_key is not None else None
    c_particles: list[dict[str, float]] = []
    for i in range(n_p):
        dz_e = [chal_early["states"][i][k] - ctrl_early["states"][i][k] for k in range(6)]
        dz_l = [chal_late["states"][i][k] - ctrl_late["states"][i][k] for k in range(6)]
        dm_e = [chal_early["memories"][i][k] - ctrl_early["memories"][i][k] for k in range(N_MEMORIES)]
        dm_l = [chal_late["memories"][i][k] - ctrl_late["memories"][i][k] for k in range(N_MEMORIES)]
        feats_raw = [*dz_e, *dz_l, *dm_e, *dm_l]
        feats = [(feats_raw[j] - fmean[j]) / scale[j] for j in range(len(scale))]
        pred = {}
        for row_idx, name in enumerate(C_FIELDS):
            val = bias[row_idx] + math.fsum(weights[row_idx][j] * feats[j] for j in range(len(feats)))
            if rng is not None and res_std[row_idx] > 0.0:
                val += rng.gauss(0.0, res_std[row_idx])
            pred[name] = float(val)
        c_particles.append(pred)
    return {
        "c_particles": c_particles,
        "ctrl_late": ctrl_late,
        "chal_late": chal_late,
    }


def _snapshot_summary(snapshot: dict[str, Any]) -> list[float]:
    aligned = snapshot["aligned"]
    out: list[float] = []
    for key in ("rate", "blood_pressure", "filtration"):
        vals = aligned[key]
        n = len(vals)
        mean_all = math.fsum(vals) / n
        early = math.fsum(vals[:15]) / 15.0
        late = math.fsum(vals[-15:]) / 15.0
        slope = late - early
        var = math.fsum((v - mean_all) ** 2 for v in vals) / n
        out.extend([mean_all, late, slope, math.sqrt(max(var, 0.0))])
    return out


def predict_retrieval_weights(
    query_case: dict[str, Any],
    train_cases: list[dict[str, Any]],
    temperature: float = 0.75,
) -> list[float]:
    """L14 cheapest retrieval-kernel baseline weights over training prefixes."""
    train_vecs = [_snapshot_summary(c["snapshot"]) for c in train_cases]
    dims = len(train_vecs[0])
    means = [math.fsum(v[d] for v in train_vecs) / len(train_vecs) for d in range(dims)]
    stds = []
    for d in range(dims):
        var = math.fsum((v[d] - means[d]) ** 2 for v in train_vecs) / len(train_vecs)
        stds.append(max(math.sqrt(var), 1e-6))
    q_vec = _snapshot_summary(query_case["snapshot"])
    q_posture = query_case["posture_at_as_of"]
    dists = []
    for idx, t_case in enumerate(train_cases):
        t_vec = train_vecs[idx]
        dist2 = math.fsum(((q_vec[d] - t_vec[d]) / stds[d]) ** 2 for d in range(dims)) / dims
        if t_case["posture_at_as_of"] != q_posture:
            dist2 += 2.0
        dists.append(dist2)
    min_d = min(dists)
    raw = [math.exp(-(d - min_d) / temperature) for d in dists]
    total = math.fsum(raw)
    return [w / total for w in raw]


def weighted_quantile(values: list[float], weights: list[float], q: float) -> float:
    pairs = sorted(zip(values, weights), key=lambda item: item[0])
    acc = 0.0
    for val, w in pairs:
        acc += w
        if acc >= q:
            return float(val)
    return float(pairs[-1][0])


def summarize_c_errors(
    truths: list[dict[str, float]],
    preds: list[dict[str, float]],
    floors: list[dict[str, float]] | None = None,
) -> dict[str, Any]:
    per_field: dict[str, Any] = {}
    all_abs: list[float] = []
    all_sq: list[float] = []
    for field in C_FIELDS:
        errs = [abs(preds[i][field] - truths[i][field]) for i in range(len(truths))]
        sqs = [(preds[i][field] - truths[i][field]) ** 2 for i in range(len(truths))]
        mae = math.fsum(errs) / len(errs)
        rmse = math.sqrt(math.fsum(sqs) / len(sqs))
        sorted_errs = sorted(errs)
        p90 = sorted_errs[min(len(sorted_errs) - 1, int(0.9 * len(sorted_errs)))]
        entry: dict[str, Any] = {"mae": mae, "rmse": rmse, "p90_ae": p90}
        if floors is not None:
            floor_mae = math.fsum(floors[i][field] for i in range(len(floors))) / len(floors)
            sig_mae = math.fsum(abs(truths[i][field]) for i in range(len(truths))) / len(truths)
            entry["two_step_cap_floor_mae"] = floor_mae
            entry["challenge_signal_to_floor"] = sig_mae / max(floor_mae, 1e-12)
            entry["error_to_floor_ratio"] = mae / max(floor_mae, 1e-12)
        per_field[field] = entry
        all_abs.extend(errs)
        all_sq.extend(sqs)
    return {
        "overall_mae": math.fsum(all_abs) / len(all_abs),
        "overall_rmse": math.sqrt(math.fsum(all_sq) / len(all_sq)),
        "per_field": per_field,
    }


def summarize_s_errors(
    truths: list[dict[str, float]],
    preds: list[dict[str, float]],
) -> dict[str, Any]:
    per_field: dict[str, Any] = {}
    for field in S_FIELDS:
        errs = [abs(preds[i][field] - truths[i][field]) for i in range(len(truths))]
        sqs = [(preds[i][field] - truths[i][field]) ** 2 for i in range(len(truths))]
        per_field[field] = {
            "mae": math.fsum(errs) / len(errs),
            "rmse": math.sqrt(math.fsum(sqs) / len(sqs)),
        }
    return {"per_field": per_field}


def compute_sbc_ranks(
    truths: list[dict[str, float]],
    particle_ensembles: list[list[dict[str, float]]],
) -> dict[str, Any]:
    """Simulation-based calibration normalized rank statistics and 1-sample KS vs Uniform(0,1)."""
    out: dict[str, Any] = {}
    for field in C_FIELDS:
        ranks = []
        for truth, ens in zip(truths, particle_ensembles):
            t_val = truth[field]
            draws = [p[field] for p in ens]
            less = sum(1 for v in draws if v < t_val)
            ranks.append((less + 0.5) / (len(draws) + 1.0))
        ranks.sort()
        n = len(ranks)
        mean_r = math.fsum(ranks) / n
        std_r = math.sqrt(math.fsum((r - mean_r) ** 2 for r in ranks) / n)
        ks_d = max(max(abs((i + 1) / n - r), abs(r - i / n)) for i, r in enumerate(ranks))
        out[field] = {"mean": mean_r, "std": std_r, "ks_d": ks_d, "n": n}
    return out


def compute_tarp_coverage(
    truths: list[dict[str, float]],
    particle_ensembles: list[list[dict[str, float]]],
    levels: tuple[float, ...] = (0.5, 0.9),
    seed: int = 19,
) -> dict[str, Any]:
    """Lemos et al. Test of Accuracy with Random Points multivariate posterior coverage."""
    rng = random.Random(seed)
    n_cases = len(truths)
    vecs_t = [[truths[i][f] for f in C_FIELDS] for i in range(n_cases)]
    scale = []
    for k in range(len(C_FIELDS)):
        vals = [v[k] for v in vecs_t]
        m = math.fsum(vals) / n_cases
        var = math.fsum((v - m) ** 2 for v in vals) / n_cases
        scale.append(max(math.sqrt(var), 1e-6))

    alphas = []
    for idx in range(n_cases):
        ens_vecs = [[(p[f] - vecs_t[idx][k]) / scale[k] for k, f in enumerate(C_FIELDS)] for p in particle_ensembles[idx]]
        ref = [rng.uniform(-2.0, 2.0) for _ in range(len(C_FIELDS))]
        d_true = math.sqrt(math.fsum(r * r for r in ref))
        closer = 0
        for p in ens_vecs:
            d_p = math.sqrt(math.fsum((p[k] - ref[k]) ** 2 for k in range(len(C_FIELDS))))
            if d_p < d_true:
                closer += 1
        alphas.append(closer / len(ens_vecs))

    coverage = {}
    for lvl in levels:
        frac = sum(1 for a in alphas if a <= lvl) / len(alphas)
        coverage[f"{int(lvl * 100)}pct"] = {
            "nominal": lvl,
            "empirical": frac,
            "abs_error": abs(frac - lvl),
        }
    return coverage


def select_maneuver_eig(
    particles_c: list[dict[str, float]],
    particles_y_by_action: dict[str, list[dict[str, float]]],
    noise_std: dict[str, float],
    action_cost: dict[str, float] | None = None,
    posture_at_as_of: str = "flat",
) -> dict[str, Any]:
    """Selects passive_observation vs {sit, tilt, stand} via expected posterior C_t variance reduction."""
    costs = action_cost or {"passive_observation": 0.0, "sit": 0.002, "tilt": 0.003, "stand": 0.004}
    n = len(particles_c)
    c_scale = {}
    prior_var = {}
    for f in C_FIELDS:
        vals = [p[f] for p in particles_c]
        m = math.fsum(vals) / n
        v = math.fsum((x - m) ** 2 for x in vals) / n
        c_scale[f] = max(v, 1e-8)
        prior_var[f] = v
    total_prior_norm_var = math.fsum(prior_var[f] / c_scale[f] for f in C_FIELDS)

    utilities: dict[str, float] = {}
    info_gains: dict[str, float] = {}
    for action in DIAG_ACTIONS:
        if action == "passive_observation" or action == posture_at_as_of:
            info_gains[action] = 0.0
            utilities[action] = -costs[action]
            continue
        ys = particles_y_by_action[action]
        exp_post_var = 0.0
        for s_idx in range(n):
            y_sim = ys[s_idx]
            logw = []
            for j in range(n):
                ll = -0.5 * math.fsum(
                    ((y_sim[k] - ys[j][k]) / max(noise_std[k], 1e-6)) ** 2 for k in ("rate_rise", "pressure_fall")
                )
                logw.append(ll)
            max_lw = max(logw)
            ws = [math.exp(lw - max_lw) for lw in logw]
            w_sum = math.fsum(ws)
            ws = [w / w_sum for w in ws]
            sample_var = 0.0
            for f in C_FIELDS:
                mean_f = math.fsum(ws[j] * particles_c[j][f] for j in range(n))
                var_f = math.fsum(ws[j] * ((particles_c[j][f] - mean_f) ** 2) for j in range(n))
                sample_var += var_f / c_scale[f]
            exp_post_var += sample_var / n
        eig = max(0.0, total_prior_norm_var - exp_post_var)
        info_gains[action] = eig
        utilities[action] = eig - costs[action]

    best_action = max(DIAG_ACTIONS, key=lambda a: (utilities[a], -costs[a], a == "passive_observation"))
    return {
        "best_action": best_action,
        "utilities": utilities,
        "info_gains": info_gains,
    }


def update_belief_with_maneuver_obs(
    particles_c: list[dict[str, float]],
    particles_y: list[dict[str, float]],
    observed_y: dict[str, float],
    noise_std: dict[str, float],
) -> dict[str, float]:
    logw = []
    for ys in particles_y:
        ll = -0.5 * math.fsum(
            ((observed_y[k] - ys[k]) / max(noise_std[k], 1e-6)) ** 2 for k in ("rate_rise", "pressure_fall")
        )
        logw.append(ll)
    max_lw = max(logw)
    ws = [math.exp(lw - max_lw) for lw in logw]
    total = math.fsum(ws)
    ws = [w / total for w in ws]
    return {f: float(math.fsum(ws[i] * particles_c[i][f] for i in range(len(particles_c)))) for f in C_FIELDS}


def _weighted_quantile_draws(values: list[float], weights: list[float] | None) -> dict[str, Any]:
    if weights is None:
        s = sorted(values)
        n = len(s)
        mean_v = math.fsum(s) / n
        sd_v = math.sqrt(math.fsum((x - mean_v) ** 2 for x in s) / n)
        return {
            "mean": mean_v,
            "sd": sd_v,
            "q05": s[max(0, int(0.05 * (n - 1)))],
            "q50": s[int(0.50 * (n - 1))],
            "q95": s[min(n - 1, int(0.95 * (n - 1)))],
        }
    mean_v = math.fsum(w * v for w, v in zip(weights, values))
    sd_v = math.sqrt(math.fsum(w * (v - mean_v) ** 2 for w, v in zip(weights, values)))
    return {
        "mean": mean_v,
        "sd": sd_v,
        "q05": weighted_quantile(values, weights, 0.05),
        "q50": weighted_quantile(values, weights, 0.50),
        "q95": weighted_quantile(values, weights, 0.95),
    }


def compute_support_diagnostics(
    particles_z300: list[list[float]],
    kernel_params: dict[str, Any],
) -> dict[str, Any]:
    lo_bounds = kernel_params["support_min"]
    hi_bounds = kernel_params["support_max"]
    excursions = 0
    max_dist = 0.0
    for pools in particles_z300:
        outside = False
        for val, lo, hi in zip(pools, lo_bounds, hi_bounds):
            span = max(hi - lo, 1.0)
            if val < lo:
                outside = True
                max_dist = max(max_dist, (lo - val) / span)
            elif val > hi:
                outside = True
                max_dist = max(max_dist, (val - hi) / span)
        if outside:
            excursions += 1
    return {
        "status": "outside_support" if excursions > 0 else "inside_support",
        "distance": float(max_dist),
        "excursion_count": int(excursions),
        "clamped": False,
    }


def build_pilot_belief_messages(
    case: dict[str, Any],
    engine_commit: str,
    artifact_digest: str,
    frozen_digest: str | None,
    model_hash: str,
    packet_hashes_digest: str,
    c_particles: list[dict[str, float]],
    s_particles: list[dict[str, float]],
    eig_result: dict[str, Any],
    support: dict[str, Any] | None = None,
    floor_bounds: dict[str, float] | None = None,
    provenance: str = "approximate",
    claim_mode: str = "direction_only",
) -> dict[str, dict[str, Any]]:
    """Constructs and validates ng.belief/1 ask, belief, and readout messages for a pilot case."""
    ask_id = f"gp19-{case['case_id']}-ask"
    snap_digest = case["snapshot"]["snapshot_digest"]
    binding = {
        "engine_commit": engine_commit,
        "model_hash": model_hash,
        "packet_hashes_digest": packet_hashes_digest,
        "artifact_digest": artifact_digest,
        "frozen_digest": frozen_digest,
        "snapshot_digest": snap_digest,
        "as_of_ns": str(case["snapshot"]["as_of_ns"]),
        "non_clinical_notice": "Synthetic fixture exploratory belief; not clinical guidance.",
    }
    support_obj = dict(support) if support is not None else {
        "status": "inside_support",
        "distance": 0.0,
        "excursion_count": 0,
        "clamped": False,
    }
    action_costs = {"passive_observation": 0.0, "sit": 0.002, "tilt": 0.003, "stand": 0.004}
    candidate_actions = [
        {
            "id": act,
            "action_kind": "passive_observation" if act == "passive_observation" else "diagnostic_maneuver",
            "delay_ns": "0" if act == "passive_observation" else "5000000000",
            "cost": action_costs[act],
        }
        for act in DIAG_ACTIONS
    ]
    ask_msg = sign_message(
        {
            "schema_version": SCHEMA_VERSION,
            "kind": "ask",
            "ask_id": ask_id,
            "horizon_ns": "300000000000",
            "requested_headroom": list(C_FIELDS),
            "candidate_actions": candidate_actions,
            "binding": binding,
        }
    )
    validate_message(ask_msg)

    c_summary = {
        field: _weighted_quantile_draws([p[field] for p in c_particles], None) for field in C_FIELDS
    }
    s_summary = {
        field: _weighted_quantile_draws([p[field] for p in s_particles], None) for field in S_FIELDS
    }
    floors = floor_bounds if floor_bounds is not None else {
        "rate_rise": 0.015,
        "pressure_fall": 0.5,
        "late_rate": 0.005,
        "late_pressure": 0.1,
    }
    headroom_quantiles = [
        {
            "target": field,
            "q05": c_summary[field]["q05"],
            "median": c_summary[field]["q50"],
            "q95": c_summary[field]["q95"],
            "two_step_cap_floor": float(floors.get(field, 0.0)),
        }
        for field in C_FIELDS
    ]
    gain_ranking = sorted(
        [
            {
                "id": act,
                "action_kind": "passive_observation" if act == "passive_observation" else "diagnostic_maneuver",
                "bits": max(0.0, float(eig_result["info_gains"].get(act, 0.0))),
                "se_bits": 0.0,
                "delay_ns": "0" if act == "passive_observation" else "5000000000",
                "utility": float(eig_result["utilities"].get(act, -action_costs[act])),
            }
            for act in DIAG_ACTIONS
        ],
        key=lambda row: row["utility"],
        reverse=True,
    )
    belief_msg = sign_message(
        {
            "schema_version": SCHEMA_VERSION,
            "kind": "belief",
            "ask_id": ask_id,
            "provenance": provenance,
            "claim_mode": claim_mode,
            "support": support_obj,
            "headroom_quantiles": headroom_quantiles,
            "gain_ranking": gain_ranking,
            "binding": binding,
        }
    )
    validate_message(belief_msg)

    s_units = {
        "leg_interstitium_water": "mL",
        "leg_veins_water": "mL",
        "central_veins_water": "mL",
        "sympathetic_traffic": "au",
        "arterial_pressure": "mmHg",
    }
    readout_msg = sign_message(
        {
            "schema_version": SCHEMA_VERSION,
            "kind": "readout",
            "ask_id": ask_id,
            "provenance": provenance,
            "claim_mode": claim_mode,
            "attributions": [
                {"channel": field, "value": s_summary[field]["q50"], "unit": s_units[field]}
                for field in S_FIELDS
            ],
            "support": support_obj,
            "binding": binding,
        }
    )
    validate_message(readout_msg)
    return {"ask": ask_msg, "belief": belief_msg, "readout": readout_msg}


def _weighted_c_mean(particles: list[dict[str, float]], weights: list[float] | None = None) -> dict[str, float]:
    n = len(particles)
    ws = [1.0 / n] * n if weights is None else weights
    return {f: float(math.fsum(w * p[f] for w, p in zip(ws, particles))) for f in C_FIELDS}


def _weighted_s_mean(particles: list[dict[str, float]], weights: list[float] | None = None) -> dict[str, float]:
    n = len(particles)
    ws = [1.0 / n] * n if weights is None else weights
    return {f: float(math.fsum(w * p[f] for w, p in zip(ws, particles))) for f in S_FIELDS}


def _top_k_retrieval_pairs(
    query_case: dict[str, Any],
    train_cases: list[dict[str, Any]],
    weights: list[float],
    k: int = 3,
) -> list[tuple[str, float]]:
    candidates = [
        (train_cases[i]["case_id"], weights[i])
        for i in range(len(train_cases))
        if train_cases[i]["posture_at_as_of"] != query_case["challenge_posture"]
    ]
    if not candidates:
        candidates = [(train_cases[i]["case_id"], weights[i]) for i in range(len(train_cases))]
    candidates.sort(key=lambda item: item[1], reverse=True)
    top = candidates[:k]
    total = math.fsum(w for _, w in top)
    return [(cid, w / total) for cid, w in top]


def _resample_train_states(
    train_cases: list[dict[str, Any]],
    weights: list[float],
    n_particles: int = 64,
) -> list[list[float]]:
    pool_keys = (
        "right_atrium_water",
        "left_ventricle_water",
        "systemic_arteries_water",
        "central_veins_water",
        "leg_veins_water",
        "leg_interstitium_water",
    )
    z_train = [split_pool_initial([float(c["s_targets"][k]) for k in pool_keys]) for c in train_cases]
    out: list[list[float]] = []
    cdf = []
    acc = 0.0
    for w in weights:
        acc += w
        cdf.append(acc)
    for i in range(n_particles):
        u = (i + 0.5) / n_particles
        chosen = len(cdf) - 1
        for idx, c_val in enumerate(cdf):
            if u <= c_val:
                chosen = idx
                break
        out.append(list(z_train[chosen]))
    return out


def _benchmark_beelink_rk4(
    driver: Path,
    kernel_params: dict[str, Any],
    sample_z300: list[list[float]],
    repeats: int = 25,
) -> dict[str, Any]:
    n_p = len(sample_z300)
    m0 = [[0.0] * N_MEMORIES for _ in range(n_p)]
    tr0 = [[0.0] * N_TRAITS for _ in range(n_p)]
    spec = write_stoich_spec(
        kernel_params,
        POSTURE_DRIVES["stand"],
        [(sample_z300[i], m0[i], tr0[i]) for i in range(n_p)],
        until_ns=300_000_000_000,
        dt_ns=1_000_000_000,
    )
    wall_ms_list: list[float] = []
    max_ledger = 0.0
    halvings = 0
    excursions = 0
    parity_all = True
    for _ in range(repeats):
        meta = run_rust_rk4_batch(driver, spec)
        wall_ms_list.append(float(meta["wall_ms"]))
        max_ledger = max(max_ledger, float(meta["max_ledger_ratio"]))
        halvings += int(meta["halvings"])
        excursions += int(meta["excursions"])
        parity_all = parity_all and bool(meta["batch_bit_parity"])
    wall_ms_list.sort()
    return {
        "particles": n_p,
        "until_s": 300,
        "repeats": repeats,
        "p50_wall_ms": wall_ms_list[len(wall_ms_list) // 2],
        "p95_wall_ms": wall_ms_list[min(len(wall_ms_list) - 1, int(0.95 * (len(wall_ms_list) - 1)))],
        "batch_bit_parity": parity_all,
        "max_ledger_ratio": max_ledger,
        "total_halvings": halvings,
        "total_excursions": excursions,
    }


def evaluate_pilot(
    dataset: dict[str, Any],
    artifact: dict[str, Any],
    driver: Path,
    work_dir: Path,
) -> dict[str, Any]:
    """Computes full 2x2 matrix, SBC/TARP, floor margins, closed-loop EIG, and ng.belief/1 checks."""
    train_cases = [c for c in dataset["cases"] if c["split"] == "train"]
    heldout = [c for c in dataset["cases"] if c["split"] != "train"]
    novel_cases = [c for c in heldout if c["split"] == "heldout_novel_history"]
    offgrid_cases = [c for c in heldout if c["split"] == "heldout_offgrid_timing"]
    kernel_params = artifact["kernel_params"]
    belief_preds = artifact["belief_predictions"]

    offgrid_branch_pairs: list[tuple[str, str]] = []
    offgrid_weights_map: dict[str, list[tuple[str, float]]] = {}
    for c in offgrid_cases:
        ws = predict_retrieval_weights(c, train_cases)
        topk = _top_k_retrieval_pairs(c, train_cases, ws, k=3)
        offgrid_weights_map[c["case_id"]] = topk
        for tid, _ in topk:
            offgrid_branch_pairs.append((c["case_id"], tid))

    cases_by_id = {c["case_id"]: c for c in dataset["cases"]}
    eval_root = work_dir / "retrieval_branches_matrix"
    row1_offgrid_preds: dict[str, dict[str, float]] = {}
    for c in offgrid_cases:
        topk = offgrid_weights_map[c["case_id"]]
        pair_results = []
        for tid, w in topk:
            sub_ds = {
                "cases": [
                    c,
                    cases_by_id[tid],
                ]
            }
            pair_sub_dir = eval_root / tid
            res = branch_train_checkpoints_for_challenges(
                sub_ds, driver, pair_sub_dir, [(c["case_id"], tid)], dataset["source_commit"]
            )
            pair_results.append((res[c["case_id"]], w))
        row1_offgrid_preds[c["case_id"]] = {
            f: float(math.fsum(w * r[f] for r, w in pair_results)) for f in C_FIELDS
        }

    row1_preds: dict[str, dict[str, float]] = {}
    row2_preds: dict[str, dict[str, float]] = {}
    row3_preds: dict[str, dict[str, float]] = {}
    row4_preds: dict[str, dict[str, float]] = {}
    row1_ens: dict[str, list[dict[str, float]]] = {}
    row2_ens: dict[str, list[dict[str, float]]] = {}
    row3_ens: dict[str, list[dict[str, float]]] = {}
    row4_ens: dict[str, list[dict[str, float]]] = {}
    s_preds: dict[str, dict[str, float]] = {}

    def adapt_belief_posture(bp_rec: dict[str, Any], posture: str) -> list[dict[str, float]]:
        if posture == "stand":
            return bp_rec["c_particles"]
        out_p = []
        d_post = bp_rec["diag_particles"][posture]
        d_stand = bp_rec["diag_particles"]["stand"]
        for cp, dp, ds in zip(bp_rec["c_particles"], d_post, d_stand):
            r_ratio = min(1.25, max(0.15, dp["rate_rise"] / max(abs(ds["rate_rise"]), 0.05)))
            p_ratio = min(1.25, max(0.15, dp["pressure_fall"] / max(abs(ds["pressure_fall"]), 0.5)))
            out_p.append(
                {
                    "rate_rise": float(dp["rate_rise"]),
                    "pressure_fall": float(dp["pressure_fall"]),
                    "late_rate": float(cp["late_rate"] * r_ratio),
                    "late_pressure": float(cp["late_pressure"] * p_ratio),
                }
            )
        return out_p

    for c in heldout:
        cid = c["case_id"]
        ws = predict_retrieval_weights(c, train_cases)
        if c["split"] == "heldout_novel_history":
            row1_preds[cid] = {
                f: float(math.fsum(ws[i] * train_cases[i]["c_targets"][f] for i in range(len(train_cases))))
                for f in C_FIELDS
            }
            cdf = []
            acc = 0.0
            for w in ws:
                acc += w
                cdf.append(acc)
            ens1 = []
            for p_i in range(64):
                u = (p_i + 0.5) / 64.0
                ch = next((j for j, cv in enumerate(cdf) if u <= cv), len(cdf) - 1)
                ens1.append(dict(train_cases[ch]["c_targets"]))
            row1_ens[cid] = ens1
        else:
            row1_preds[cid] = row1_offgrid_preds[cid]
            row1_ens[cid] = [dict(row1_offgrid_preds[cid]) for _ in range(64)]

        bp = belief_preds[cid]
        c_row2 = adapt_belief_posture(bp, c["challenge_posture"])
        row2_ens[cid] = c_row2
        row2_preds[cid] = _weighted_c_mean(c_row2)
        s_preds[cid] = _weighted_s_mean(bp["s_particles"])

        z300_ret = _resample_train_states(train_cases, ws, n_particles=64)
        m0 = [[0.0] * N_MEMORIES for _ in range(64)]
        tr0 = [[0.0] * N_TRAITS for _ in range(64)]
        rk4_3 = rollout_c_via_rust(
            driver,
            kernel_params,
            z300_ret,
            m0,
            tr0,
            c["posture_at_as_of"],
            c["challenge_posture"],
            c["challenge_ms"],
            noise_seed_key=derive_inference_key(artifact["kernel_digest"], c["snapshot"]["snapshot_digest"], cid, 3),
        )
        row3_ens[cid] = rk4_3["c_particles"]
        row3_preds[cid] = _weighted_c_mean(rk4_3["c_particles"])

        rk4_4 = rollout_c_via_rust(
            driver,
            kernel_params,
            bp["z300_particles"],
            [[0.0] * N_MEMORIES for _ in range(len(bp["z300_particles"]))],
            [[0.0] * N_TRAITS for _ in range(len(bp["z300_particles"]))],
            c["posture_at_as_of"],
            c["challenge_posture"],
            c["challenge_ms"],
            noise_seed_key=derive_inference_key(artifact["kernel_digest"], c["snapshot"]["snapshot_digest"], cid, 4),
        )
        row4_ens[cid] = rk4_4["c_particles"]
        row4_preds[cid] = _weighted_c_mean(rk4_4["c_particles"])

    def eval_row(preds_map: dict[str, dict[str, float]], ens_map: dict[str, list[dict[str, float]]]) -> dict[str, Any]:
        novel_m = summarize_c_errors(
            [c["c_targets"] for c in novel_cases],
            [preds_map[c["case_id"]] for c in novel_cases],
            [c["two_step_cap"]["abs_diff"] for c in novel_cases],
        )
        off_m = summarize_c_errors(
            [c["c_targets"] for c in offgrid_cases],
            [preds_map[c["case_id"]] for c in offgrid_cases],
            [c["two_step_cap"]["abs_diff"] for c in offgrid_cases],
        )
        all_m = summarize_c_errors(
            [c["c_targets"] for c in heldout],
            [preds_map[c["case_id"]] for c in heldout],
            [c["two_step_cap"]["abs_diff"] for c in heldout],
        )
        sbc = compute_sbc_ranks([c["c_targets"] for c in heldout], [ens_map[c["case_id"]] for c in heldout])
        tarp = compute_tarp_coverage([c["c_targets"] for c in heldout], [ens_map[c["case_id"]] for c in heldout])
        return {
            "all_heldout": all_m,
            "heldout_novel_history": novel_m,
            "heldout_offgrid_timing": off_m,
            "sbc": sbc,
            "tarp": tarp,
        }

    model_hash = hashlib.sha256(dataset["source_commit"].encode("utf-8")).hexdigest()
    red_digest = artifact["kernel_digest"]
    zero_sha = hashlib.sha256(dataset["source_commit"].encode("utf-8")).hexdigest()
    dataset_digest = hashlib.sha256(
        json.dumps([c["case_id"] for c in dataset["cases"]], separators=(",", ":")).encode("utf-8")
    ).hexdigest()
    train_script_path = HERE / "pilot_train.py"
    train_script_sha = hashlib.sha256(train_script_path.read_bytes()).hexdigest() if train_script_path.is_file() else zero_sha
    manifest = sign_artifact_manifest(
        {
            "schema_version": 1,
            "artifact_kind": "gp_model",
            "family": "gp19_belief_rk4_slice",
            "claim_label": "approximate",
            "claim_level": "direction_only",
            "conserving": True,
            "continuous_rate": True,
            "engine_commit": dataset["source_commit"],
            "crates_tree_digest": zero_sha,
            "model_hash": model_hash,
            "dataset_manifest_digest": dataset_digest,
            "packet_hashes_digest": zero_sha,
            "reduction_digest": red_digest,
            "frozen_digest": red_digest,
            "train_script_sha256": train_script_sha,
            "training_seed": 20261214,
            "runtime_env_digest": hashlib.sha256(sys.version.encode("utf-8")).hexdigest(),
            "weights_sha256": artifact["belief_summary"]["weights_sha256"],
            "outside_checks": [
                {
                    "citation": "unmet-independent-outside-physiology-synthetic-teacher-only",
                    "source_set_tag": "gp19-slice-synthetic-calibration-v1",
                    "claim_mode": "direction_only",
                }
            ],
            "feature_accounting": {
                "c_targets": list(C_FIELDS),
                "s_targets": list(S_FIELDS),
                "rk4_memory_ablation": "pool_initialized_m300_zero_prior_to_ctrl_prestep",
            },
        }
    )
    validate_artifact_manifest(
        manifest,
        active_frozen_digest=red_digest,
        expected_model_hash=model_hash,
        expected_reduction_digest=red_digest,
    )

    noise_diag = {"rate_rise": 0.03, "pressure_fall": 2.0}
    calib_floor_bounds = {
        "rate_rise": max(artifact["kernel_params"]["c_readout"]["residual_std"][0], 0.015),
        "pressure_fall": max(artifact["kernel_params"]["c_readout"]["residual_std"][1], 0.5),
        "late_rate": max(artifact["kernel_params"]["c_readout"]["residual_std"][2], 0.005),
        "late_pressure": max(artifact["kernel_params"]["c_readout"]["residual_std"][3], 0.1),
    }
    eig_passive_preds = []
    eig_selected_preds = []
    eig_random_preds = []
    eig_choices = []
    belief_messages_validated = 0
    support_diagnostics = {}

    def measured_diag_obs(case_rec: dict[str, Any], action: str) -> dict[str, float]:
        obs_true = case_rec["diag_targets"][action]
        draw_rng = random.Random(int(hashlib.sha256(f"{case_rec['case_id']}:{action}".encode("utf-8")).hexdigest()[:16], 16))
        return {
            "rate_rise": obs_true["rate_rise"] + draw_rng.gauss(0.0, 0.015),
            "pressure_fall": obs_true["pressure_fall"] + draw_rng.gauss(0.0, 1.0),
        }

    for c in heldout:
        cid = c["case_id"]
        bp = belief_preds[cid]
        support_diag = compute_support_diagnostics(bp["z300_particles"], kernel_params)
        support_diagnostics[cid] = support_diag
        c_eval_parts = adapt_belief_posture(bp, c["challenge_posture"])
        eig_res = select_maneuver_eig(
            c_eval_parts, bp["diag_particles"], noise_diag, posture_at_as_of=c["posture_at_as_of"]
        )
        msgs = build_pilot_belief_messages(
            c,
            engine_commit=dataset["source_commit"],
            artifact_digest=manifest["artifact_digest"],
            frozen_digest=red_digest,
            model_hash=model_hash,
            packet_hashes_digest=zero_sha,
            c_particles=c_eval_parts,
            s_particles=bp["s_particles"],
            eig_result=eig_res,
            support=support_diag,
            floor_bounds=calib_floor_bounds,
        )
        for m in msgs.values():
            validate_message(m)
            belief_messages_validated += 1

        prior_mean = _weighted_c_mean(c_eval_parts)
        eig_passive_preds.append(prior_mean)

        act = eig_res["best_action"]
        eig_choices.append({"case_id": cid, "posture_at_as_of": c["posture_at_as_of"], "action": act, "eig": eig_res["info_gains"][act]})
        if act == "passive_observation":
            eig_selected_preds.append(prior_mean)
        else:
            obs_meas = measured_diag_obs(c, act)
            eig_selected_preds.append(
                update_belief_with_maneuver_obs(c_eval_parts, bp["diag_particles"][act], obs_meas, noise_diag)
            )

        avail_acts = [a for a in ("sit", "tilt", "stand") if a != c["posture_at_as_of"]]
        rand_idx = int(hashlib.sha256(cid.encode("utf-8")).hexdigest()[:8], 16) % len(avail_acts)
        rand_act = avail_acts[rand_idx]
        rand_meas = measured_diag_obs(c, rand_act)
        eig_random_preds.append(
            update_belief_with_maneuver_obs(c_eval_parts, bp["diag_particles"][rand_act], rand_meas, noise_diag)
        )

    truths_all = [c["c_targets"] for c in heldout]
    beelink_bench = _benchmark_beelink_rk4(driver, kernel_params, belief_preds[heldout[0]["case_id"]]["z300_particles"])
    report = {
        "schema": SCHEMA_VERSION,
        "dataset_source_commit": dataset["source_commit"],
        "kernel_digest": artifact["kernel_digest"],
        "l3_seed_invariance_digest": artifact["l3_seed_invariance_digest"],
        "artifact_manifest": manifest,
        "belief_messages_validated": belief_messages_validated,
        "belief_ryzen_summary": artifact["belief_summary"],
        "beelink_rk4_benchmark": beelink_bench,
        "matrix_2x2": {
            "row1_retrieval_engine_branch": eval_row(row1_preds, row1_ens),
            "row2_belief_direct": eval_row(row2_preds, row2_ens),
            "row3_retrieval_fp64_rk4": eval_row(row3_preds, row3_ens),
            "row4_belief_fp64_rk4": eval_row(row4_preds, row4_ens),
        },
        "s_targets_unscored_heldout": summarize_s_errors([c["s_targets"] for c in heldout], [s_preds[c["case_id"]] for c in heldout]),
        "closed_loop_eig": {
            "passive_observation": summarize_c_errors(truths_all, eig_passive_preds),
            "random_maneuver": summarize_c_errors(truths_all, eig_random_preds),
            "eig_selected": summarize_c_errors(truths_all, eig_selected_preds),
            "choices": eig_choices,
        },
    }
    out_path = work_dir / "pilot_report.json"
    out_bytes = json.dumps(report, indent=2, sort_keys=True).encode("utf-8")
    out_path.write_bytes(out_bytes)
    (work_dir / "pilot_report.sha256").write_text(f"{hashlib.sha256(out_bytes).hexdigest()}  pilot_report.json\n")
    return report


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Evaluate GP 19 2x2 matrix and closed-loop EIG")
    sub = parser.add_subparsers(dest="cmd", required=True)
    ev = sub.add_parser("evaluate")
    ev.add_argument("--dataset", type=Path, required=True)
    ev.add_argument("--artifact", type=Path, required=True)
    ev.add_argument("--driver", type=Path, required=True)
    ev.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv)
    if args.cmd == "evaluate":
        ds = json.loads(args.dataset.read_text())
        art = json.loads(args.artifact.read_text())
        report = evaluate_pilot(ds, art, args.driver, args.out)
        print(
            json.dumps(
                {
                    "row1_rmse": report["matrix_2x2"]["row1_retrieval_engine_branch"]["all_heldout"]["overall_rmse"],
                    "row2_rmse": report["matrix_2x2"]["row2_belief_direct"]["all_heldout"]["overall_rmse"],
                    "row3_rmse": report["matrix_2x2"]["row3_retrieval_fp64_rk4"]["all_heldout"]["overall_rmse"],
                    "row4_rmse": report["matrix_2x2"]["row4_belief_fp64_rk4"]["all_heldout"]["overall_rmse"],
                    "beelink_p95_ms": report["beelink_rk4_benchmark"]["p95_wall_ms"],
                    "belief_messages_validated": report["belief_messages_validated"],
                }
            )
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
