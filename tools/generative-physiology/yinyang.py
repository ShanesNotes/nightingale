"""Pure-stdlib ng.yin-yang/1 Draft-07 schema validator and GP 19 rule checks."""
from __future__ import annotations

import ast
import hashlib
import inspect
import json
import math
import pathlib
import re
from typing import Any

SCHEMA_PATH = pathlib.Path(__file__).resolve().parent / "spec" / "ng.yin-yang-1.schema.json"
HEX64_RE = re.compile(r"^[0-9a-f]{64}$")

FORBIDDEN_ADVANCE_TOKENS = ("observation", "lens", "reading", "observer")
ALLOWED_PROVENANCE = frozenset({"proposal_only", "validated", "approximate", "untested"})
ALLOWED_CLAIM_MODES = frozenset({"direction_only", "calibrated_synthetic", "clinical_magnitude"})
REQUIRES_OUTSIDE_CHECKS = frozenset({"gp_model", "observer", "chart_inference"})


class YinYangError(ValueError):
    """Raised when a message or model artifact violates ng.yin-yang/1 or L1/L3/L4/L5/L10/L11."""


def canonical_json(value: Any) -> str:
    return json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False)


def digest_without_key(payload: dict[str, Any], key: str) -> str:
    stripped = {k: v for k, v in payload.items() if k != key}
    return hashlib.sha256(canonical_json(stripped).encode("utf-8")).hexdigest()


def sign_message(message: dict[str, Any]) -> dict[str, Any]:
    signed = dict(message)
    signed["payload_sha256"] = digest_without_key(signed, "payload_sha256")
    return signed


def sign_artifact_manifest(manifest: dict[str, Any]) -> dict[str, Any]:
    signed = dict(manifest)
    signed["artifact_digest"] = digest_without_key(signed, "artifact_digest")
    return signed


def load_schema(path: pathlib.Path = SCHEMA_PATH) -> dict[str, Any]:
    return json.loads(path.read_text(encoding="utf-8"))


def _resolve_ref(ref: str, root: dict[str, Any]) -> dict[str, Any]:
    if not ref.startswith("#/"):
        raise YinYangError(f"unsupported schema $ref: {ref}")
    node: Any = root
    for part in ref[2:].split("/"):
        if not isinstance(node, dict) or part not in node:
            raise YinYangError(f"missing schema target: {ref}")
        node = node[part]
    return node


def _check_type(value: Any, expected: str, path: str) -> None:
    if expected == "object":
        if not isinstance(value, dict):
            raise YinYangError(f"{path}: expected object")
    elif expected == "array":
        if not isinstance(value, list):
            raise YinYangError(f"{path}: expected array")
    elif expected == "string":
        if not isinstance(value, str):
            raise YinYangError(f"{path}: expected string")
    elif expected == "boolean":
        if not isinstance(value, bool):
            raise YinYangError(f"{path}: expected boolean")
    elif expected == "integer":
        if isinstance(value, bool) or not isinstance(value, int):
            raise YinYangError(f"{path}: expected integer")
    elif expected == "number":
        if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(float(value)):
            raise YinYangError(f"{path}: expected finite number")
    elif expected == "null":
        if value is not None:
            raise YinYangError(f"{path}: expected null")


def _validate_node(value: Any, node: dict[str, Any], root: dict[str, Any], path: str) -> None:
    if "$ref" in node:
        _validate_node(value, _resolve_ref(node["$ref"], root), root, path)
        return
    if "oneOf" in node:
        matches = 0
        errors: list[str] = []
        for sub in node["oneOf"]:
            try:
                _validate_node(value, sub, root, path)
                matches += 1
            except YinYangError as exc:
                errors.append(str(exc))
        if matches != 1:
            raise YinYangError(f"{path}: expected exactly 1 oneOf match, got {matches}: {'; '.join(errors)}")
        return
    if "const" in node and (value != node["const"] or type(value) is not type(node["const"])):
        raise YinYangError(f"{path}: expected const {node['const']!r}")
    if "enum" in node and value not in node["enum"]:
        raise YinYangError(f"{path}: value {value!r} not in enum {node['enum']!r}")
    if "type" in node:
        _check_type(value, node["type"], path)
    if isinstance(value, str):
        if "minLength" in node and len(value) < node["minLength"]:
            raise YinYangError(f"{path}: shorter than minLength {node['minLength']}")
        if "maxLength" in node and len(value) > node["maxLength"]:
            raise YinYangError(f"{path}: longer than maxLength {node['maxLength']}")
        if "pattern" in node and re.match(node["pattern"], value) is None:
            raise YinYangError(f"{path}: failed pattern {node['pattern']}")
    if not isinstance(value, bool) and isinstance(value, (int, float)):
        if "minimum" in node and float(value) < float(node["minimum"]):
            raise YinYangError(f"{path}: {value} below minimum {node['minimum']}")
    if isinstance(value, list):
        if "minItems" in node and len(value) < node["minItems"]:
            raise YinYangError(f"{path}: fewer than {node['minItems']} items")
        item_schema = node.get("items")
        if item_schema is not None:
            for idx, item in enumerate(value):
                _validate_node(item, item_schema, root, f"{path}[{idx}]")
    if isinstance(value, dict):
        for req in node.get("required", ()):
            if req not in value:
                raise YinYangError(f"{path}: missing required field {req!r}")
        props = node.get("properties", {})
        if node.get("additionalProperties") is False:
            extra = sorted(k for k in value if k not in props)
            if extra:
                raise YinYangError(f"{path}: forbidden extra properties {extra}")
        for key, prop_schema in props.items():
            if key in value:
                _validate_node(value[key], prop_schema, root, f"{path}.{key}")


def validate_message(message: dict[str, Any], schema: dict[str, Any] | None = None) -> None:
    """Validates an ng.yin-yang/1 message against the Draft-07 schema and canonical SHA-256."""
    if not isinstance(message, dict):
        raise YinYangError("message must be a JSON object")
    schema_obj = schema if schema is not None else load_schema()
    _validate_node(message, schema_obj, schema_obj, "$")
    expected_sha = digest_without_key(message, "payload_sha256")
    if message.get("payload_sha256") != expected_sha:
        raise YinYangError("payload_sha256 disagrees with canonical JSON payload")


def verify_checkpoint_binding(checkpoint_bytes: bytes, recorded_sha256: str) -> None:
    """L1: host verifies checkpoint bytes match archive-recorded SHA-256 before Session::resume."""
    if not HEX64_RE.match(recorded_sha256):
        raise YinYangError("L1: recorded_sha256 must be 64 lowercase hex characters")
    actual = hashlib.sha256(checkpoint_bytes).hexdigest()
    if actual != recorded_sha256:
        raise YinYangError(f"L1: checkpoint sha256 {actual} disagrees with recorded {recorded_sha256}")


def check_advance_signature(advance_fn: Any) -> None:
    """L3: forward dynamics signature never accepts observations, lenses, or observation seeds."""
    sig = inspect.signature(advance_fn)
    bad = sorted(
        name
        for name in sig.parameters
        if any(token in name.lower() for token in FORBIDDEN_ADVANCE_TOKENS)
    )
    if bad:
        raise YinYangError(f"L3: advance signature leaks reading arguments: {bad}")


def check_cadence_invariance(state_a: bytes, state_b: bytes) -> None:
    """L3: query cadence and observation seed never alter forward physiological state bits."""
    if state_a != state_b:
        raise YinYangError("L3: serialized forward state diverged across query cadences or observation seeds")


def derive_inference_key(
    artifact_digest: str,
    snapshot_digest: str,
    ask_id: str,
    ordinal: int,
    domain: str = "ng.yin-yang/1.inference",
) -> str:
    """L4: derives a domain-separated deterministic inference key from immutable inputs."""
    if ordinal < 0:
        raise YinYangError("L4: ordinal must be non-negative")
    payload = canonical_json(
        {
            "artifact_digest": artifact_digest,
            "ask_id": ask_id,
            "domain": domain,
            "ordinal": ordinal,
            "snapshot_digest": snapshot_digest,
        }
    )
    return hashlib.sha256(payload.encode("utf-8")).hexdigest()


def scan_unkeyed_randomness(source_text: str) -> list[str]:
    """L4: flags unkeyed RNG calls or wall clocks inside generative model code."""
    tree = ast.parse(source_text)
    findings: list[str] = []
    for node in ast.walk(tree):
        if isinstance(node, ast.Call):
            target = ""
            if isinstance(node.func, ast.Attribute) and isinstance(node.func.value, ast.Name):
                target = f"{node.func.value.id}.{node.func.attr}"
            elif isinstance(node.func, ast.Attribute) and isinstance(node.func.value, ast.Attribute):
                if isinstance(node.func.value.value, ast.Name):
                    target = f"{node.func.value.value.id}.{node.func.value.attr}.{node.func.attr}"
            if target.startswith(("random.", "np.random.")) or target in {"time.time", "time.monotonic"}:
                findings.append(f"line {node.lineno}: unkeyed call {target}")
            elif target in {"torch.rand", "torch.randn", "torch.randint"}:
                has_gen = any(kw.arg == "generator" for kw in node.keywords)
                if not has_gen:
                    findings.append(f"line {node.lineno}: {target} missing explicit generator=")
    return findings


def check_replay_bitwise(full_bytes: bytes, chunked_bytes: bytes, resumed_bytes: bytes) -> None:
    """L5: full, arbitrarily chunked, and checkpoint-resumed trajectories match bit-for-bit."""
    if full_bytes != chunked_bytes or full_bytes != resumed_bytes:
        raise YinYangError("L5: replay bits differ across full, chunked, or checkpoint-resumed runs")


def validate_artifact_manifest(
    manifest: dict[str, Any],
    *,
    active_frozen_digest: str | None = None,
    expected_model_hash: str | None = None,
    expected_reduction_digest: str | None = None,
    weights_bytes: bytes | None = None,
    engine_law_sources: set[str] | None = None,
) -> None:
    """L7 & L10: checks artifact_manifest.json digest chain, conserving invariants, and outside checks."""
    required = {
        "schema_version",
        "artifact_kind",
        "family",
        "claim_label",
        "claim_level",
        "conserving",
        "continuous_rate",
        "engine_commit",
        "crates_tree_digest",
        "model_hash",
        "dataset_manifest_digest",
        "packet_hashes_digest",
        "reduction_digest",
        "frozen_digest",
        "train_script_sha256",
        "training_seed",
        "runtime_env_digest",
        "weights_sha256",
        "outside_checks",
        "feature_accounting",
        "artifact_digest",
    }
    missing = sorted(required - manifest.keys())
    if missing:
        raise YinYangError(f"L10: missing artifact_manifest fields: {missing}")
    if manifest["schema_version"] != 1:
        raise YinYangError("L10: unsupported schema_version")
    if manifest["claim_label"] not in ALLOWED_PROVENANCE:
        raise YinYangError(f"L10: invalid claim_label {manifest['claim_label']!r}")
    for key in (
        "crates_tree_digest",
        "model_hash",
        "dataset_manifest_digest",
        "packet_hashes_digest",
        "train_script_sha256",
        "runtime_env_digest",
        "weights_sha256",
        "artifact_digest",
    ):
        val = manifest[key]
        if not isinstance(val, str) or not HEX64_RE.match(val):
            raise YinYangError(f"L10: invalid sha256 field {key}")
    if manifest["artifact_digest"] != digest_without_key(manifest, "artifact_digest"):
        raise YinYangError("L10: artifact_digest mismatch")
    if weights_bytes is not None:
        actual_w = hashlib.sha256(weights_bytes).hexdigest()
        if actual_w != manifest["weights_sha256"]:
            raise YinYangError("L10: CorruptArtifact weights_sha256 mismatch")
    if expected_model_hash is not None and manifest["model_hash"] != expected_model_hash:
        raise YinYangError("L10: ArtifactMismatch model_hash mismatch")
    if manifest["conserving"]:
        red = manifest["reduction_digest"]
        if not isinstance(red, str) or not HEX64_RE.match(red):
            raise YinYangError("L10: conserving artifact requires reduction_digest")
        if expected_reduction_digest is not None and red != expected_reduction_digest:
            raise YinYangError("L10: ArtifactMismatch reduction_digest mismatch")
    if active_frozen_digest is not None:
        f_dig = manifest["frozen_digest"]
        if f_dig != active_frozen_digest:
            raise YinYangError("L10: ArtifactMismatch frozen_digest disagrees with active FROZEN")
    if manifest["artifact_kind"] in REQUIRES_OUTSIDE_CHECKS:
        checks = manifest["outside_checks"]
        if not isinstance(checks, list) or not checks:
            raise YinYangError("L7/L10: physiological artifact requires non-empty outside_checks")
        for check in checks:
            if check.get("claim_mode") not in ALLOWED_CLAIM_MODES:
                raise YinYangError("L7: invalid outside check claim_mode")
            if engine_law_sources and check.get("citation") in engine_law_sources:
                raise YinYangError(f"L7: outside check citation {check.get('citation')!r} collides with engine_law_sources")


def check_support_invariance_and_strata(
    support: dict[str, Any],
    report: dict[str, Any],
    state_cutoff_a: bytes,
    state_cutoff_b: bytes,
) -> None:
    """L11: verifies zero clamping, cutoff state-bit invariance, and stratified reporting."""
    if support.get("clamped") is not False:
        raise YinYangError("L11: support.clamped must remain false")
    if state_cutoff_a != state_cutoff_b:
        raise YinYangError("L11: support cutoff altered physiological state bits")
    excursions = int(support.get("excursion_count", 0))
    strata = report.get("strata", {})
    if "inside_support" not in strata or "all" not in strata:
        raise YinYangError("L11: report must include inside_support and all strata")
    if excursions > 0 and "outside_support" not in strata:
        raise YinYangError("L11: outside_support stratum missing when excursion_count > 0")
