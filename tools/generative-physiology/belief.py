"""Pure-stdlib ng.belief/1 Draft-07 schema validator and GP 19 rule checks."""
from __future__ import annotations

import ast
import hashlib
import inspect
import json
import math
import pathlib
import re
from typing import Any

SCHEMA_PATH = pathlib.Path(__file__).resolve().parent / "spec" / "ng.belief-1.schema.json"
HEX64_RE = re.compile(r"^[0-9a-f]{64}$")

ALLOWED_ADVANCE_PARAMS = frozenset(
    {"self", "cls", "state", "z", "m", "traits", "theta", "drive", "controls", "until_ns", "dt_ns", "t_ns", "particle"}
)
ALLOWED_PROVENANCE = frozenset({"proposal_only", "validated", "approximate", "untested"})
ALLOWED_ARTIFACT_KINDS = frozenset(
    {"start_proposer", "emulator_stage_a", "emulator_stage_b", "gp_model", "observer", "chart_inference"}
)
ALLOWED_CLAIM_MODES = frozenset({"direction_only", "calibrated_synthetic", "clinical_magnitude"})
REQUIRES_OUTSIDE_CHECKS = frozenset({"gp_model", "observer", "chart_inference"})


class BeliefSeamError(ValueError):
    """Raised when a message or model artifact violates ng.belief/1 or L1/L3/L4/L5/L10/L11."""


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
        raise BeliefSeamError(f"unsupported schema $ref: {ref}")
    node: Any = root
    for part in ref[2:].split("/"):
        if not isinstance(node, dict) or part not in node:
            raise BeliefSeamError(f"missing schema target: {ref}")
        node = node[part]
    return node


def _check_type(value: Any, expected: str, path: str) -> None:
    if expected == "object":
        if not isinstance(value, dict):
            raise BeliefSeamError(f"{path}: expected object")
    elif expected == "array":
        if not isinstance(value, list):
            raise BeliefSeamError(f"{path}: expected array")
    elif expected == "string":
        if not isinstance(value, str):
            raise BeliefSeamError(f"{path}: expected string")
    elif expected == "boolean":
        if not isinstance(value, bool):
            raise BeliefSeamError(f"{path}: expected boolean")
    elif expected == "integer":
        if isinstance(value, bool) or not isinstance(value, int):
            raise BeliefSeamError(f"{path}: expected integer")
    elif expected == "number":
        if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(float(value)):
            raise BeliefSeamError(f"{path}: expected finite number")
    elif expected == "null":
        if value is not None:
            raise BeliefSeamError(f"{path}: expected null")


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
            except BeliefSeamError as exc:
                errors.append(str(exc))
        if matches != 1:
            raise BeliefSeamError(f"{path}: expected exactly 1 oneOf match, got {matches}: {'; '.join(errors)}")
        return
    if "const" in node and (value != node["const"] or type(value) is not type(node["const"])):
        raise BeliefSeamError(f"{path}: expected const {node['const']!r}")
    if "enum" in node and value not in node["enum"]:
        raise BeliefSeamError(f"{path}: value {value!r} not in enum {node['enum']!r}")
    if "type" in node:
        _check_type(value, node["type"], path)
    if isinstance(value, str):
        if "minLength" in node and len(value) < node["minLength"]:
            raise BeliefSeamError(f"{path}: shorter than minLength {node['minLength']}")
        if "maxLength" in node and len(value) > node["maxLength"]:
            raise BeliefSeamError(f"{path}: longer than maxLength {node['maxLength']}")
        if "pattern" in node and re.match(node["pattern"], value) is None:
            raise BeliefSeamError(f"{path}: failed pattern {node['pattern']}")
    if not isinstance(value, bool) and isinstance(value, (int, float)):
        if "minimum" in node and float(value) < float(node["minimum"]):
            raise BeliefSeamError(f"{path}: {value} below minimum {node['minimum']}")
    if isinstance(value, list):
        if "minItems" in node and len(value) < node["minItems"]:
            raise BeliefSeamError(f"{path}: fewer than {node['minItems']} items")
        item_schema = node.get("items")
        if item_schema is not None:
            for idx, item in enumerate(value):
                _validate_node(item, item_schema, root, f"{path}[{idx}]")
    if isinstance(value, dict):
        for req in node.get("required", ()):
            if req not in value:
                raise BeliefSeamError(f"{path}: missing required field {req!r}")
        props = node.get("properties", {})
        if node.get("additionalProperties") is False:
            extra = sorted(k for k in value if k not in props)
            if extra:
                raise BeliefSeamError(f"{path}: forbidden extra properties {extra}")
        for key, prop_schema in props.items():
            if key in value:
                _validate_node(value[key], prop_schema, root, f"{path}.{key}")


def validate_message(message: dict[str, Any], schema: dict[str, Any] | None = None) -> None:
    """Validates an ng.belief/1 message against the Draft-07 schema and canonical SHA-256."""
    if not isinstance(message, dict):
        raise BeliefSeamError("message must be a JSON object")
    schema_obj = schema if schema is not None else load_schema()
    _validate_node(message, schema_obj, schema_obj, "$")
    expected_sha = digest_without_key(message, "payload_sha256")
    if message.get("payload_sha256") != expected_sha:
        raise BeliefSeamError("payload_sha256 disagrees with canonical JSON payload")


def verify_checkpoint_binding(checkpoint_bytes: bytes, recorded_sha256: str) -> None:
    """L1: host verifies checkpoint bytes match archive-recorded SHA-256 before Session::resume."""
    if not HEX64_RE.match(recorded_sha256):
        raise BeliefSeamError("L1: recorded_sha256 must be 64 lowercase hex characters")
    actual = hashlib.sha256(checkpoint_bytes).hexdigest()
    if actual != recorded_sha256:
        raise BeliefSeamError(f"L1: checkpoint sha256 {actual} disagrees with recorded {recorded_sha256}")


def check_advance_signature(advance_fn: Any) -> None:
    """L3: forward dynamics signature only accepts allowed state, trait, drive, and time arguments."""
    sig = inspect.signature(advance_fn)
    bad = sorted(name for name in sig.parameters if name.lower() not in ALLOWED_ADVANCE_PARAMS)
    if bad:
        raise BeliefSeamError(f"L3: advance signature includes disallowed parameter(s): {bad}")


def check_cadence_invariance(state_a: bytes, state_b: bytes) -> None:
    """L3: query cadence and observation seed never alter forward physiological state bits."""
    if state_a != state_b:
        raise BeliefSeamError("L3: serialized forward state diverged across query cadences or observation seeds")


def derive_inference_key(
    artifact_digest: str,
    snapshot_digest: str,
    ask_id: str,
    ordinal: int,
    domain: str = "ng.belief/1.inference",
) -> str:
    """L4: derives a domain-separated deterministic inference key from immutable inputs."""
    if ordinal < 0:
        raise BeliefSeamError("L4: ordinal must be non-negative")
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


def _resolve_call_name(func: ast.AST, aliases: dict[str, str]) -> str:
    parts: list[str] = []
    cur: ast.AST = func
    while isinstance(cur, ast.Attribute):
        parts.append(cur.attr)
        cur = cur.value
    if not isinstance(cur, ast.Name):
        return ""
    parts.append(cur.id)
    parts.reverse()
    head = aliases.get(parts[0], parts[0])
    if len(parts) == 1:
        return head
    return head + "." + ".".join(parts[1:])


def _is_none_expr(node: ast.AST) -> bool:
    return isinstance(node, ast.Constant) and node.value is None


def scan_unkeyed_randomness(source_text: str) -> list[str]:
    """L4: flags unkeyed RNG calls (through imports or aliases) or wall clocks inside generative model code."""
    tree = ast.parse(source_text)
    aliases: dict[str, str] = {"np": "numpy"}
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for item in node.names:
                aliases[item.asname or item.name.split(".")[0]] = (
                    item.name if item.asname else item.name.split(".")[0]
                )
        elif isinstance(node, ast.ImportFrom) and node.module:
            for item in node.names:
                aliases[item.asname or item.name] = f"{node.module}.{item.name}"

    findings: list[str] = []
    torch_rng = {"torch.rand", "torch.randn", "torch.randint", "torch.randperm", "torch.normal"}
    for node in ast.walk(tree):
        if not isinstance(node, ast.Call):
            continue
        target = _resolve_call_name(node.func, aliases)
        if not target:
            continue
        if target.startswith("random.") or target in {"time.time", "time.monotonic", "time.perf_counter"}:
            findings.append(f"line {node.lineno}: unkeyed call {target}")
        elif target == "numpy.random.default_rng":
            seed_arg = node.args[0] if node.args else next(
                (kw.value for kw in node.keywords if kw.arg == "seed"),
                None,
            )
            if seed_arg is None or _is_none_expr(seed_arg):
                findings.append(f"line {node.lineno}: numpy.random.default_rng missing explicit non-None seed")
        elif target.startswith("numpy.random."):
            findings.append(f"line {node.lineno}: unkeyed call {target}")
        elif target in torch_rng:
            gen_kw = next((kw for kw in node.keywords if kw.arg == "generator"), None)
            if gen_kw is None or _is_none_expr(gen_kw.value):
                findings.append(f"line {node.lineno}: {target} missing explicit non-None generator=")
    return findings


def check_replay_bitwise(full_bytes: bytes, chunked_bytes: bytes, resumed_bytes: bytes) -> None:
    """L5: full, arbitrarily chunked, and checkpoint-resumed trajectories match bit-for-bit."""
    if full_bytes != chunked_bytes or full_bytes != resumed_bytes:
        raise BeliefSeamError("L5: replay bits differ across full, chunked, or checkpoint-resumed runs")


def validate_artifact_manifest(
    manifest: dict[str, Any],
    *,
    active_frozen_digest: str | None = None,
    expected_model_hash: str | None = None,
    expected_reduction_digest: str | None = None,
    weights_bytes: bytes | None = None,
    engine_law_sources: set[str] | None = None,
    teacher_packet_kind: str = "synthetic_fixture",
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
        raise BeliefSeamError(f"L10: missing artifact_manifest fields: {missing}")
    if manifest["schema_version"] != 1:
        raise BeliefSeamError("L10: unsupported schema_version")
    if manifest["artifact_kind"] not in ALLOWED_ARTIFACT_KINDS:
        raise BeliefSeamError(f"L10: unknown artifact_kind {manifest['artifact_kind']!r}")
    if manifest["claim_label"] not in ALLOWED_PROVENANCE:
        raise BeliefSeamError(f"L10: invalid claim_label {manifest['claim_label']!r}")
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
            raise BeliefSeamError(f"L10: invalid sha256 field {key}")
    if manifest["artifact_digest"] != digest_without_key(manifest, "artifact_digest"):
        raise BeliefSeamError("L10: artifact_digest mismatch")
    if weights_bytes is not None:
        actual_w = hashlib.sha256(weights_bytes).hexdigest()
        if actual_w != manifest["weights_sha256"]:
            raise BeliefSeamError("L10: CorruptArtifact weights_sha256 mismatch")
    if expected_model_hash is not None and manifest["model_hash"] != expected_model_hash:
        raise BeliefSeamError("L10: ArtifactMismatch model_hash mismatch")

    f_dig = manifest["frozen_digest"]
    if f_dig is not None and (not isinstance(f_dig, str) or not HEX64_RE.match(f_dig)):
        raise BeliefSeamError("L10: frozen_digest must be null or 64-hex sha256")
    if active_frozen_digest is not None and f_dig != active_frozen_digest:
        raise BeliefSeamError("L10: ArtifactMismatch frozen_digest disagrees with active FROZEN")

    red = manifest["reduction_digest"]
    if manifest["conserving"]:
        if not isinstance(red, str) or not HEX64_RE.match(red):
            raise BeliefSeamError("L10: conserving artifact requires 64-hex reduction_digest")
        if expected_reduction_digest is not None and red != expected_reduction_digest:
            raise BeliefSeamError("L10: ArtifactMismatch reduction_digest mismatch")
    else:
        if red is not None:
            raise BeliefSeamError("L10: non-conserving artifact must have reduction_digest null")
        if expected_reduction_digest is not None:
            raise BeliefSeamError("L10: ArtifactMismatch non-conserving manifest cannot match reduction_digest")

    checks = manifest["outside_checks"]
    if not isinstance(checks, list):
        raise BeliefSeamError("L7: outside_checks must be a list")
    if manifest["artifact_kind"] in REQUIRES_OUTSIDE_CHECKS and not checks:
        raise BeliefSeamError("L7/L10: physiological artifact requires non-empty outside_checks")
    for check in checks:
        if not isinstance(check, dict):
            raise BeliefSeamError("L7: outside check entry must be an object")
        citation = check.get("citation")
        source_set_tag = check.get("source_set_tag")
        claim_mode = check.get("claim_mode")
        if not isinstance(citation, str) or not citation.strip():
            raise BeliefSeamError("L7: outside check requires non-empty citation")
        if not isinstance(source_set_tag, str) or not source_set_tag.strip():
            raise BeliefSeamError("L7: outside check requires non-empty source_set_tag")
        if claim_mode not in ALLOWED_CLAIM_MODES:
            raise BeliefSeamError("L7: invalid outside check claim_mode")
        if claim_mode == "clinical_magnitude" and teacher_packet_kind != "reviewed_literature_packet":
            raise BeliefSeamError("L7: clinical_magnitude requires reviewed_literature_packet teacher")
        if engine_law_sources and citation in engine_law_sources:
            raise BeliefSeamError(f"L7: outside check citation {citation!r} collides with engine_law_sources")


def check_support_invariance_and_strata(
    support: dict[str, Any],
    report: dict[str, Any],
    state_cutoff_a: bytes,
    state_cutoff_b: bytes,
) -> None:
    """L11: verifies zero clamping, cutoff state-bit invariance, and stratified reporting."""
    if support.get("clamped") is not False:
        raise BeliefSeamError("L11: support.clamped must remain false")
    if state_cutoff_a != state_cutoff_b:
        raise BeliefSeamError("L11: support cutoff altered physiological state bits")
    excursions = int(support.get("excursion_count", 0))
    strata = report.get("strata", {})
    if "inside_support" not in strata or "all" not in strata:
        raise BeliefSeamError("L11: report must include inside_support and all strata")
    if excursions > 0 and "outside_support" not in strata:
        raise BeliefSeamError("L11: outside_support stratum missing when excursion_count > 0")
