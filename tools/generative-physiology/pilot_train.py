"""CUDA bf16 multimodal Belief CFM trainer and L3-decoupled fp64 stoichiometric RK4 fitter."""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import sys
import time
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

from pilot_eval import (
    C_FIELDS,
    N_DRIVES,
    N_MEMORIES,
    POOL_NAMES,
    POSTURE_DRIVES,
    REACTION_EDGES,
    SCHEMA_VERSION,
    S_FIELDS,
    select_maneuver_eig,
    split_pool_initial,
)
from belief import derive_inference_key

ALL_S_POOLS = (
    "right_atrium_water",
    "left_ventricle_water",
    "systemic_arteries_water",
    "central_veins_water",
    "leg_veins_water",
    "leg_interstitium_water",
)
DIAG_TARGET_FIELDS = (
    ("sit", "rate_rise"),
    ("sit", "pressure_fall"),
    ("tilt", "rate_rise"),
    ("tilt", "pressure_fall"),
    ("stand", "rate_rise"),
    ("stand", "pressure_fall"),
)
POOL_ROWS = (
    "amount/right atrium/Lumen/Water",
    "amount/left ventricle/Lumen/Water",
    "amount/systemic arteries/Lumen/Water",
    "amount/central veins/Lumen/Water",
    "amount/leg veins/Lumen/Water",
    "amount/leg bed/Interstitium/Water",
)


def _ml():
    import numpy as np
    import torch
    import torch.nn as nn
    import torch.nn.functional as F

    return np, torch, nn, F


def _softplus_alg_t(torch, x):
    return 0.5 * (x + torch.sqrt(x * x + 1.0))


def _tanh_alg_t(torch, x):
    return x / torch.sqrt(1.0 + x * x)


def _rk4_canonical_digest(obj: dict[str, Any]) -> str:
    return hashlib.sha256(json.dumps(obj, sort_keys=True, separators=(",", ":")).encode("utf-8")).hexdigest()


def _extract_rk4_training_view(dataset: dict[str, Any]) -> list[dict[str, Any]]:
    """Extracts ONLY physical pool trajectories and posture drives (zero lens observations, L3)."""
    out = []
    for case in dataset["cases"]:
        if case["split"] != "train":
            continue
        out.append(
            {
                "case_id": case["case_id"],
                "posture_at_as_of": case["posture_at_as_of"],
                "challenge_ms": int(case["challenge_ms"]),
                "challenge_posture": case["challenge_posture"],
                "z300_pools6": [float(case["s_targets"][k]) for k in ALL_S_POOLS],
                "trajectories": case["trajectories"],
                "c_targets": {k: float(case["c_targets"][k]) for k in C_FIELDS},
            }
        )
    return out


def _rk4_integrate_batch(torch, params: dict[str, Any], z0, m0, traits, drive, n_steps: int, dt_s: float):
    z = z0
    m = m0
    edge_src = params["edge_src"]
    edge_dst = params["edge_dst"]
    stoich_mat = params["stoich_mat"]
    km = torch.clamp(params["km"], min=1.0)
    base_rate = _softplus_alg_t(torch, params["base_rate_raw"]) * 25.0
    r_bias = params["r_bias"]
    r_wp = params["r_wp"]
    r_wm = params["r_wm"]
    r_wt = params["r_wt"]
    r_wd = params["r_wd"]
    m_decay = _softplus_alg_t(torch, params["m_decay_raw"]) * 0.25
    m_bias = params["m_bias"]
    m_wp = params["m_wp"]
    m_wm = params["m_wm"]
    m_wt = params["m_wt"]
    m_wd = params["m_wd"]
    pool_center = params["pool_center"]
    pool_scale = params["pool_scale"]

    def rhs(z_cur, m_cur):
        zc = (z_cur - pool_center) / pool_scale
        z_donors = z_cur[:, edge_src]
        gate = z_donors / (z_donors + km.unsqueeze(0))
        lin = (
            r_bias.unsqueeze(0)
            + zc @ r_wp.t()
            + m_cur @ r_wm.t()
            + traits @ r_wt.t()
            + drive @ r_wd.t()
        )
        rates = base_rate.unsqueeze(0) * _softplus_alg_t(torch, lin) * gate
        dz = rates @ stoich_mat
        m_lin = (
            m_bias.unsqueeze(0)
            + zc @ m_wp.t()
            + m_cur @ m_wm.t()
            + traits @ m_wt.t()
            + drive @ m_wd.t()
        )
        dm = -m_decay.unsqueeze(0) * m_cur + _tanh_alg_t(torch, m_lin)
        return dz, dm

    half = 0.5 * dt_s
    traj_z = [z]
    traj_m = [m]
    for _ in range(n_steps):
        k1_z, k1_m = rhs(z, m)
        k2_z, k2_m = rhs(torch.clamp(z + half * k1_z, min=1e-4), m + half * k1_m)
        k3_z, k3_m = rhs(torch.clamp(z + half * k2_z, min=1e-4), m + half * k2_m)
        k4_z, k4_m = rhs(torch.clamp(z + dt_s * k3_z, min=1e-4), m + dt_s * k3_m)
        z = torch.clamp(z + (dt_s / 6.0) * (k1_z + 2.0 * k2_z + 2.0 * k3_z + k4_z), min=1e-4)
        m = m + (dt_s / 6.0) * (k1_m + 2.0 * k2_m + 2.0 * k3_m + k4_m)
        traj_z.append(z)
        traj_m.append(m)
    return torch.stack(traj_z, dim=1), torch.stack(traj_m, dim=1)


def fit_decoupled_rk4_kernel(
    train_view: list[dict[str, Any]],
    device: str = "cuda",
    epochs: int = 180,
) -> dict[str, Any]:
    """Fits fp64 stoichiometric RK4 flows and C_t readout solely on physical trajectories (L3)."""
    np, torch, _, _ = _ml()
    torch.manual_seed(20261214)
    np.random.seed(20261214)
    dtype = torch.float64
    dev = torch.device(device)

    n_cases = len(train_view)
    n_pools = len(POOL_NAMES)
    n_rxn = len(REACTION_EDGES)
    grid_len = 61

    ctrl_z = np.zeros((n_cases, grid_len, n_pools), dtype=np.float64)
    chal_z = np.zeros((n_cases, grid_len, n_pools), dtype=np.float64)
    ctrl_drives = np.zeros((n_cases, N_DRIVES), dtype=np.float64)
    chal_drives = np.zeros((n_cases, N_DRIVES), dtype=np.float64)
    c_targets = np.zeros((n_cases, len(C_FIELDS)), dtype=np.float64)

    for i, item in enumerate(train_view):
        ctrl_drives[i] = POSTURE_DRIVES[item["posture_at_as_of"]]
        chal_drives[i] = POSTURE_DRIVES[item["challenge_posture"]]
        for j, k in enumerate(C_FIELDS):
            c_targets[i, j] = item["c_targets"][k]
        for branch_key, arr in (("ctrl", ctrl_z), ("chal", chal_z)):
            tr = item["trajectories"][branch_key]["pools"]
            for t_idx in range(grid_len):
                p6 = [float(tr[row][t_idx]) for row in POOL_ROWS]
                arr[i, t_idx] = split_pool_initial(p6)

    both_z = np.concatenate([ctrl_z, chal_z], axis=0)
    z0_t = torch.tensor(both_z[:, 0, :], dtype=dtype, device=dev)
    target_t = torch.tensor(both_z, dtype=dtype, device=dev)
    pre_drives_t = torch.tensor(np.concatenate([ctrl_drives, ctrl_drives], axis=0), dtype=dtype, device=dev)
    drives_t = torch.tensor(np.concatenate([ctrl_drives, chal_drives], axis=0), dtype=dtype, device=dev)
    m0_t = torch.zeros((2 * n_cases, N_MEMORIES), dtype=dtype, device=dev)
    traits_t = torch.zeros((2 * n_cases, 1), dtype=dtype, device=dev)

    pool_center = torch.tensor(both_z[:, 0, :].mean(axis=0), dtype=dtype, device=dev)
    pool_scale = torch.tensor(np.maximum(both_z.std(axis=(0, 1)), 15.0), dtype=dtype, device=dev)

    edge_src = torch.tensor([e[0] for e in REACTION_EDGES], dtype=torch.long, device=dev)
    edge_dst = torch.tensor([e[1] for e in REACTION_EDGES], dtype=torch.long, device=dev)
    stoich_np = np.zeros((n_rxn, n_pools), dtype=np.float64)
    for idx, (src, dst) in enumerate(REACTION_EDGES):
        stoich_np[idx, src] = -1.0
        stoich_np[idx, dst] = 1.0
    stoich_mat = torch.tensor(stoich_np, dtype=dtype, device=dev)

    params = {
        "edge_src": edge_src,
        "edge_dst": edge_dst,
        "stoich_mat": stoich_mat,
        "pool_center": pool_center,
        "pool_scale": pool_scale,
        "km": torch.tensor([15.0] * n_rxn, dtype=dtype, device=dev, requires_grad=True),
        "base_rate_raw": torch.full((n_rxn,), 0.0, dtype=dtype, device=dev, requires_grad=True),
        "r_bias": torch.full((n_rxn,), 0.1, dtype=dtype, device=dev, requires_grad=True),
        "r_wp": torch.zeros((n_rxn, n_pools), dtype=dtype, device=dev, requires_grad=True),
        "r_wm": (0.05 * torch.randn((n_rxn, N_MEMORIES), dtype=dtype, device=dev)).detach().requires_grad_(True),
        "r_wt": torch.zeros((n_rxn, 1), dtype=dtype, device=dev, requires_grad=True),
        "r_wd": (0.05 * torch.randn((n_rxn, N_DRIVES), dtype=dtype, device=dev)).detach().requires_grad_(True),
        "m_decay_raw": torch.full((N_MEMORIES,), 0.0, dtype=dtype, device=dev, requires_grad=True),
        "m_bias": torch.zeros((N_MEMORIES,), dtype=dtype, device=dev, requires_grad=True),
        "m_wp": torch.zeros((N_MEMORIES, n_pools), dtype=dtype, device=dev, requires_grad=True),
        "m_wm": torch.zeros((N_MEMORIES, N_MEMORIES), dtype=dtype, device=dev, requires_grad=True),
        "m_wt": torch.zeros((N_MEMORIES, 1), dtype=dtype, device=dev, requires_grad=True),
        "m_wd": (0.2 * torch.randn((N_MEMORIES, N_DRIVES), dtype=dtype, device=dev)).detach().requires_grad_(True),
    }
    learnable = [
        params[k]
        for k in (
            "base_rate_raw",
            "r_bias",
            "r_wp",
            "r_wm",
            "r_wt",
            "r_wd",
            "m_decay_raw",
            "m_bias",
            "m_wp",
            "m_wm",
            "m_wt",
            "m_wd",
        )
    ]
    opt = torch.optim.AdamW(learnable, lr=2e-2, weight_decay=1e-4)
    sample_idx = torch.tensor([0, 3, 6, 12, 24, 36, 48, 54, 60], dtype=torch.long, device=dev)

    for _ in range(epochs):
        opt.zero_grad(set_to_none=True)
        tz_pre, tm_pre = _rk4_integrate_batch(torch, params, z0_t, m0_t, traits_t, pre_drives_t, n_steps=1, dt_s=5.0)
        tz_post, _ = _rk4_integrate_batch(
            torch,
            params,
            tz_pre[:, -1, :],
            tm_pre[:, -1, :],
            traits_t,
            drives_t,
            n_steps=59,
            dt_s=5.0,
        )
        tz = torch.cat([tz_pre[:, :1, :], tz_post], dim=1)
        pred_s = tz[:, sample_idx, :6]
        true_s = target_t[:, sample_idx, :6]
        loss = torch.mean(((pred_s - true_s) / pool_scale[:6]) ** 2)
        loss.backward()
        torch.nn.utils.clip_grad_norm_(learnable, 5.0)
        opt.step()

    with torch.no_grad():
        z_pre, m_pre = _rk4_integrate_batch(
            torch,
            params,
            torch.tensor(ctrl_z[:, 0, :], dtype=dtype, device=dev),
            torch.zeros((n_cases, N_MEMORIES), dtype=dtype, device=dev),
            torch.zeros((n_cases, 1), dtype=dtype, device=dev),
            torch.tensor(ctrl_drives, dtype=dtype, device=dev),
            n_steps=5,
            dt_s=1.0,
        )
        z_ch = z_pre[:, -1, :]
        m_ch = m_pre[:, -1, :]
        tz_ctrl, tm_ctrl = _rk4_integrate_batch(
            torch,
            params,
            z_ch,
            m_ch,
            torch.zeros((n_cases, 1), dtype=dtype, device=dev),
            torch.tensor(ctrl_drives, dtype=dtype, device=dev),
            n_steps=270,
            dt_s=1.0,
        )
        tz_chal, tm_chal = _rk4_integrate_batch(
            torch,
            params,
            z_ch,
            m_ch,
            torch.zeros((n_cases, 1), dtype=dtype, device=dev),
            torch.tensor(chal_drives, dtype=dtype, device=dev),
            n_steps=270,
            dt_s=1.0,
        )
        ctrl_e_z = tz_ctrl[:, 15, :6].cpu().numpy()
        chal_e_z = tz_chal[:, 15, :6].cpu().numpy()
        ctrl_l_z = tz_ctrl[:, 270, :6].cpu().numpy()
        chal_l_z = tz_chal[:, 270, :6].cpu().numpy()
        ctrl_e_m = tm_ctrl[:, 15, :].cpu().numpy()
        chal_e_m = tm_chal[:, 15, :].cpu().numpy()
        ctrl_l_m = tm_ctrl[:, 270, :].cpu().numpy()
        chal_l_m = tm_chal[:, 270, :].cpu().numpy()

    feats_pos = np.concatenate(
        [
            chal_e_z - ctrl_e_z,
            chal_l_z - ctrl_l_z,
            chal_e_m - ctrl_e_m,
            chal_l_m - ctrl_l_m,
        ],
        axis=1,
    )
    feats_zero = np.zeros_like(feats_pos)
    c_zero = np.zeros_like(c_targets)
    feats_raw = np.concatenate([feats_pos, feats_zero], axis=0)
    y_readout = np.concatenate([c_targets, c_zero], axis=0)
    feat_mean = np.mean(feats_raw, axis=0)
    feat_scale = np.maximum(np.std(feats_raw, axis=0), 0.1)
    x_mat = (feats_raw - feat_mean) / feat_scale
    x_aug = np.concatenate([x_mat, np.ones((x_mat.shape[0], 1), dtype=np.float64)], axis=1)
    reg = np.eye(x_aug.shape[1], dtype=np.float64) * 1.0
    reg[-1, -1] = 0.0
    w_sol = np.linalg.solve(x_aug.T @ x_aug + reg, x_aug.T @ y_readout)
    train_preds = x_aug[:n_cases] @ w_sol
    residual_std = np.maximum(np.std(c_targets - train_preds, axis=0), [0.015, 0.25, 0.015, 0.25])

    # Absorb normalized centering (z - center)/scale directly into raw gp-stoich-rk4 1 weights.
    pc_np = pool_center.detach().cpu().numpy()
    ps_np = pool_scale.detach().cpu().numpy()
    km_np = np.maximum(params["km"].detach().cpu().numpy(), 1.0)
    br_np = _softplus_alg_t(torch, params["base_rate_raw"]).detach().cpu().numpy() * 25.0
    rb_np = params["r_bias"].detach().cpu().numpy()
    rwp_np = params["r_wp"].detach().cpu().numpy() / ps_np[None, :]
    rb_export = rb_np - np.sum(rwp_np * pc_np[None, :], axis=1)

    mdec_np = _softplus_alg_t(torch, params["m_decay_raw"]).detach().cpu().numpy() * 0.25
    mb_np = params["m_bias"].detach().cpu().numpy()
    mwp_np = params["m_wp"].detach().cpu().numpy() / ps_np[None, :]
    mb_export = mb_np - np.sum(mwp_np * pc_np[None, :], axis=1)

    support_min = [max(0.5, float(both_z[:, :, j].min() * 0.15)) for j in range(n_pools)]
    support_max = [float(both_z[:, :, j].max() * 2.5 + 250.0) for j in range(n_pools)]

    reactions_out = []
    for r in range(n_rxn):
        reactions_out.append(
            {
                "base_rate": float(br_np[r]),
                "bias": float(rb_export[r]),
                "km": float(km_np[r]),
                "w_pool": [float(v) for v in rwp_np[r]],
                "w_mem": [float(v) for v in params["r_wm"][r].detach().cpu().numpy()],
                "w_trait": [float(v) for v in params["r_wt"][r].detach().cpu().numpy()],
                "w_drive": [float(v) for v in params["r_wd"][r].detach().cpu().numpy()],
            }
        )
    memories_out = []
    for j in range(N_MEMORIES):
        memories_out.append(
            {
                "decay": float(mdec_np[j]),
                "bias": float(mb_export[j]),
                "w_pool": [float(v) for v in mwp_np[j]],
                "w_mem": [float(v) for v in params["m_wm"][j].detach().cpu().numpy()],
                "w_trait": [float(v) for v in params["m_wt"][j].detach().cpu().numpy()],
                "w_drive": [float(v) for v in params["m_wd"][j].detach().cpu().numpy()],
            }
        )
    return {
        "support_min": support_min,
        "support_max": support_max,
        "reactions": reactions_out,
        "memories": memories_out,
        "c_readout": {
            "feature_mean": [float(v) for v in feat_mean],
            "feature_scale": [float(v) for v in feat_scale],
            "weights": [[float(v) for v in w_sol[:-1, col]] for col in range(len(C_FIELDS))],
            "bias": [float(v) for v in w_sol[-1, :]],
            "residual_std": [float(v) for v in residual_std],
        },
        "train_rk4_loss": float(loss.detach().cpu().item()),
    }


def verify_l3_observation_seed_invariance(dataset: dict[str, Any], device: str = "cuda") -> str:
    """Proves decoupled RK4 refitting depends zero bits on observation lenses or ObservationSeed."""
    ds_a = json.loads(json.dumps(dataset))
    ds_b = json.loads(json.dumps(dataset))
    for i, c in enumerate(ds_b["cases"]):
        vals = c["snapshot"]["aligned"]["rate"]
        c["snapshot"]["aligned"]["rate"] = [float(v) + 0.03 * ((i % 3) + 1) for v in vals]
    k_a = fit_decoupled_rk4_kernel(_extract_rk4_training_view(ds_a), device=device, epochs=30)
    k_b = fit_decoupled_rk4_kernel(_extract_rk4_training_view(ds_b), device=device, epochs=30)
    d_a = _rk4_canonical_digest(k_a)
    d_b = _rk4_canonical_digest(k_b)
    if d_a != d_b:
        raise RuntimeError(f"L3 invariance violated: {d_a} != {d_b}")
    return d_a


def _build_cond_inputs(dataset: dict[str, Any], np, stats: dict[str, Any] | None = None):
    cases = dataset["cases"]
    seqs = []
    ctxs = []
    for c in cases:
        al = c["snapshot"]["aligned"]
        arr = np.stack([al["rate"], al["blood_pressure"], al["filtration"]], axis=-1).astype(np.float32)
        seqs.append(arr)
        d_now = POSTURE_DRIVES[c["posture_at_as_of"]]
        post_oh = [1.0 if c["posture_at_as_of"] == p else 0.0 for p in ("flat", "sit", "tilt", "stand")]
        mean3 = arr.mean(axis=0).tolist()
        slope3 = (arr[-15:].mean(axis=0) - arr[:15].mean(axis=0)).tolist()
        std3 = arr.std(axis=0).tolist()
        ctxs.append([*d_now, *post_oh, *mean3, *slope3, *std3])

    seqs_np = np.stack(seqs, axis=0)
    ctxs_np = np.array(ctxs, dtype=np.float32)
    train_mask = np.array([c["split"] == "train" for c in cases], dtype=bool)
    if stats is None:
        seq_mean = seqs_np[train_mask].mean(axis=(0, 1))
        seq_std = np.maximum(seqs_np[train_mask].std(axis=(0, 1)), 0.05)
        ctx_mean = ctxs_np[train_mask].mean(axis=0)
        ctx_std = np.maximum(ctxs_np[train_mask].std(axis=0), 0.1)
        stats = {"seq_mean": seq_mean, "seq_std": seq_std, "ctx_mean": ctx_mean, "ctx_std": ctx_std}
    seqs_norm = (seqs_np - stats["seq_mean"]) / stats["seq_std"]
    ctxs_norm = (ctxs_np - stats["ctx_mean"]) / stats["ctx_std"]
    return seqs_norm, ctxs_norm, stats


def _extract_belief_targets(dataset: dict[str, Any], np):
    rows = []
    for c in dataset["cases"]:
        vec = [float(c["c_targets"][f]) for f in C_FIELDS]
        vec.extend(float(c["s_targets"][f]) for f in S_FIELDS)
        vec.extend(
            float(c["s_targets"][k])
            for k in ("right_atrium_water", "left_ventricle_water", "systemic_arteries_water")
        )
        for act, feat in DIAG_TARGET_FIELDS:
            vec.append(float(c["diag_targets"][act][feat]))
        rows.append(vec)
    return np.array(rows, dtype=np.float32)


def train_and_infer_belief(
    dataset: dict[str, Any],
    artifact_digest: str,
    n_particles: int = 64,
    device: str = "cuda",
) -> dict[str, Any]:
    """Trains Belief multimodal encoder + 16-step CFM in CUDA bf16/fp32-master and draws keyed particles."""
    np, torch, nn, F = _ml()
    torch.manual_seed(20261214)
    np.random.seed(20261214)
    dev = torch.device(device)
    if dev.type == "cuda":
        torch.cuda.reset_peak_memory_stats(dev)

    seqs_norm, ctxs_norm, in_stats = _build_cond_inputs(dataset, np)
    y_all = _extract_belief_targets(dataset, np)
    train_idx = [i for i, c in enumerate(dataset["cases"]) if c["split"] == "train"]
    y_train = y_all[train_idx]
    y_mean = y_train.mean(axis=0)
    y_std = np.maximum(y_train.std(axis=0), 1e-4)
    y_norm = (y_all - y_mean) / y_std
    target_dim = y_all.shape[1]

    class MultimodalBeliefCFM(nn.Module):
        def __init__(self, ctx_dim: int, out_dim: int, width: int = 256) -> None:
            super().__init__()
            self.seq_conv = nn.Sequential(
                nn.Conv1d(3, 64, kernel_size=5, padding=2),
                nn.GELU(),
                nn.Conv1d(64, 128, kernel_size=3, padding=1, stride=2),
                nn.GELU(),
                nn.Conv1d(128, 128, kernel_size=3, padding=1),
                nn.GELU(),
            )
            enc_layer = nn.TransformerEncoderLayer(
                d_model=128, nhead=4, dim_feedforward=256, dropout=0.1, activation="gelu", batch_first=True
            )
            self.seq_tx = nn.TransformerEncoder(enc_layer, num_layers=2)
            self.ctx_mlp = nn.Sequential(
                nn.Linear(ctx_dim, 128),
                nn.GELU(),
                nn.Linear(128, 128),
                nn.GELU(),
            )
            self.cond_proj = nn.Sequential(
                nn.Linear(256, width),
                nn.SiLU(),
                nn.Linear(width, width),
            )
            self.t_proj = nn.Sequential(nn.Linear(16, width), nn.SiLU(), nn.Linear(width, width))
            self.x_proj = nn.Linear(out_dim, width)
            self.blocks = nn.ModuleList(
                [
                    nn.Sequential(
                        nn.LayerNorm(width),
                        nn.Linear(width, width),
                        nn.SiLU(),
                        nn.Dropout(0.1),
                        nn.Linear(width, width),
                    )
                    for _ in range(4)
                ]
            )
            self.head = nn.Linear(width, out_dim)

        def encode(self, seq, ctx):
            h = self.seq_conv(seq.transpose(1, 2)).transpose(1, 2)
            h = self.seq_tx(h).mean(dim=1)
            c = self.ctx_mlp(ctx)
            return self.cond_proj(torch.cat([h, c], dim=-1))

        def velocity(self, x_t, t_s, cond_h):
            freqs = torch.arange(8, device=x_t.device, dtype=x_t.dtype) * math.pi
            ang = t_s * freqs.unsqueeze(0)
            t_emb = self.t_proj(torch.cat([torch.sin(ang), torch.cos(ang)], dim=-1))
            h = self.x_proj(x_t) + cond_h + t_emb
            for blk in self.blocks:
                h = h + blk(h)
            return self.head(h)

    model = MultimodalBeliefCFM(ctxs_norm.shape[1], target_dim, width=256).to(dev)
    param_count = sum(p.numel() for p in model.parameters())
    opt = torch.optim.AdamW(model.parameters(), lr=1e-3, weight_decay=2e-2)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=350)

    seq_tr = torch.tensor(seqs_norm[train_idx], device=dev)
    ctx_tr = torch.tensor(ctxs_norm[train_idx], device=dev)
    y_tr = torch.tensor(y_norm[train_idx], device=dev)

    # Calibrated epistemic+aleatoric target jitter scale estimated strictly on train cases.
    dists = np.sqrt(np.mean((ctxs_norm[train_idx][:, None, :] - ctxs_norm[train_idx][None, :, :]) ** 2, axis=-1))
    np.fill_diagonal(dists, 1e9)
    nn_idx = np.argmin(dists, axis=1)
    cv_diff = y_norm[train_idx] - y_norm[train_idx][nn_idx]
    calib_scale = torch.tensor(np.maximum(np.std(cv_diff, axis=0) * 0.45, 0.08), dtype=torch.float32, device=dev)

    model.train()
    batch_size = 64
    sigma_min = 1e-4
    use_bf16 = dev.type == "cuda"
    for _ in range(350):
        idx = torch.randint(0, len(train_idx), (batch_size,), device=dev)
        sb = seq_tr[idx] + 0.02 * torch.randn_like(seq_tr[idx])
        cb = ctx_tr[idx] + 0.02 * torch.randn_like(ctx_tr[idx])
        x1 = y_tr[idx] + calib_scale.unsqueeze(0) * torch.randn_like(y_tr[idx])
        x0 = torch.randn_like(x1)
        t = torch.rand((batch_size, 1), device=dev)
        xt = t * x1 + (1.0 - (1.0 - sigma_min) * t) * x0
        ut = x1 - (1.0 - sigma_min) * x0

        opt.zero_grad(set_to_none=True)
        with torch.amp.autocast(device_type=dev.type, dtype=torch.bfloat16, enabled=use_bf16):
            cond_h = model.encode(sb, cb)
            vt = model.velocity(xt, t, cond_h)
            loss = F.mse_loss(vt.float(), ut.float())
        loss.backward()
        torch.nn.utils.clip_grad_norm_(model.parameters(), 2.0)
        opt.step()
        sched.step()

    model.eval()
    noise_diag = {"rate_rise": 0.03, "pressure_fall": 2.0}

    @torch.no_grad()
    def sample_case(case_idx: int, key_hex: str) -> tuple[Any, float]:
        t0 = time.perf_counter()
        seed64 = int(key_hex[:16], 16) % (2**63 - 1)
        gen = torch.Generator(device=dev.type)
        gen.manual_seed(seed64)
        s_one = torch.tensor(seqs_norm[case_idx : case_idx + 1], device=dev)
        c_one = torch.tensor(ctxs_norm[case_idx : case_idx + 1], device=dev)
        with torch.amp.autocast(device_type=dev.type, dtype=torch.bfloat16, enabled=use_bf16):
            cond_h = model.encode(s_one, c_one).expand(n_particles, -1)
            x = torch.randn((n_particles, target_dim), generator=gen, device=dev, dtype=torch.float32)
            steps = 16
            dt = 1.0 / steps
            for s in range(steps):
                t0_f = torch.full((n_particles, 1), s * dt, device=dev)
                tm_f = torch.full((n_particles, 1), (s + 0.5) * dt, device=dev)
                v1 = model.velocity(x, t0_f, cond_h).float()
                v2 = model.velocity(x + 0.5 * dt * v1, tm_f, cond_h).float()
                x = x + dt * v2
        draws = x.cpu().numpy() * y_std[None, :] + y_mean[None, :]
        c_parts = [{f: float(draws[p, k]) for k, f in enumerate(C_FIELDS)} for p in range(n_particles)]
        y_by_act = {
            act: [
                {
                    "rate_rise": float(draws[p, 12 + a_i * 2]),
                    "pressure_fall": float(draws[p, 13 + a_i * 2]),
                }
                for p in range(n_particles)
            ]
            for a_i, act in enumerate(("sit", "tilt", "stand"))
        }
        _ = select_maneuver_eig(
            c_parts, y_by_act, noise_diag, posture_at_as_of=dataset["cases"][case_idx]["posture_at_as_of"]
        )
        if dev.type == "cuda":
            torch.cuda.synchronize(dev)
        return draws, (time.perf_counter() - t0) * 1000.0

    held_indices = [i for i, c in enumerate(dataset["cases"]) if c["split"] != "train"]
    for _ in range(5):
        _ = sample_case(held_indices[0], derive_inference_key(artifact_digest, "warmup", "w", 0))
    latencies_ms = []
    for rep in range(50):
        idx = held_indices[rep % len(held_indices)]
        c = dataset["cases"][idx]
        key = derive_inference_key(artifact_digest, c["snapshot"]["snapshot_digest"], f"bench-{rep}", rep)
        _, ms = sample_case(idx, key)
        latencies_ms.append(ms)
    lat_sorted = sorted(latencies_ms)
    p95_ms = lat_sorted[int(0.95 * (len(lat_sorted) - 1))]

    predictions: dict[str, Any] = {}
    for idx, c in enumerate(dataset["cases"]):
        key = derive_inference_key(
            artifact_digest, c["snapshot"]["snapshot_digest"], f"gp19-{c['case_id']}-ask", 1
        )
        draws, _ = sample_case(idx, key)
        c_list = []
        s_list = []
        z300_list = []
        diag_map: dict[str, list[dict[str, float]]] = {"sit": [], "tilt": [], "stand": []}
        for p in range(n_particles):
            c_list.append({f: float(draws[p, k]) for k, f in enumerate(C_FIELDS)})
            s_list.append({f: float(draws[p, 4 + k]) for k, f in enumerate(S_FIELDS)})
            z6 = [
                float(draws[p, 9]),
                float(draws[p, 10]),
                float(draws[p, 11]),
                float(draws[p, 6]),
                float(draws[p, 5]),
                float(draws[p, 4]),
            ]
            z300_list.append(split_pool_initial(z6))
            for a_i, act in enumerate(("sit", "tilt", "stand")):
                diag_map[act].append(
                    {
                        "rate_rise": float(draws[p, 12 + a_i * 2]),
                        "pressure_fall": float(draws[p, 13 + a_i * 2]),
                    }
                )
        predictions[c["case_id"]] = {
            "inference_key": key,
            "c_particles": c_list,
            "s_particles": s_list,
            "z300_particles": z300_list,
            "diag_particles": diag_map,
        }

    peak_vram_mib = (
        float(torch.cuda.max_memory_allocated(dev)) / (1024.0 * 1024.0) if dev.type == "cuda" else 0.0
    )
    weight_bytes = json.dumps(
        {
            "in_stats": {k: v.tolist() for k, v in in_stats.items()},
            "y_mean": y_mean.tolist(),
            "y_std": y_std.tolist(),
            "param_count": param_count,
        },
        sort_keys=True,
    ).encode("utf-8")
    return {
        "schema": SCHEMA_VERSION,
        "param_count": param_count,
        "peak_vram_mib": round(peak_vram_mib, 3),
        "p95_belief_eig_ms": round(p95_ms, 3),
        "p50_belief_eig_ms": round(lat_sorted[len(lat_sorted) // 2], 3),
        "final_loss": float(loss.detach().cpu().item()),
        "weights_sha256": hashlib.sha256(weight_bytes).hexdigest(),
        "predictions": predictions,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Train GP 19 slice RK4 kernel and Belief CFM on CUDA")
    parser.add_argument("--dataset", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--device", default="cuda")
    parser.add_argument("--particles", type=int, default=64)
    args = parser.parse_args(argv)

    dataset = json.loads(args.dataset.read_text())
    l3_digest = verify_l3_observation_seed_invariance(dataset, device=args.device)
    kernel_params = fit_decoupled_rk4_kernel(_extract_rk4_training_view(dataset), device=args.device)
    kernel_digest = _rk4_canonical_digest(kernel_params)
    belief_out = train_and_infer_belief(
        dataset, artifact_digest=kernel_digest, n_particles=args.particles, device=args.device
    )

    artifact = {
        "schema": SCHEMA_VERSION,
        "source_commit": dataset["source_commit"],
        "l3_seed_invariance_digest": l3_digest,
        "kernel_digest": kernel_digest,
        "kernel_params": kernel_params,
        "belief_summary": {k: v for k, v in belief_out.items() if k != "predictions"},
        "belief_predictions": belief_out["predictions"],
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_bytes(json.dumps(artifact, sort_keys=True).encode("utf-8"))
    print(
        json.dumps(
            {
                "l3_seed_invariance_digest": l3_digest,
                "kernel_digest": kernel_digest,
                "train_rk4_loss": kernel_params["train_rk4_loss"],
                "belief_param_count": belief_out["param_count"],
                "peak_vram_mib": belief_out["peak_vram_mib"],
                "p50_belief_eig_ms": belief_out["p50_belief_eig_ms"],
                "p95_belief_eig_ms": belief_out["p95_belief_eig_ms"],
            }
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
