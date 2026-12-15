"""Pipeline smoke test for the RL stack. Performs NO training.

Exercises, and records to JSON:
  1. the environment contract against the labelled test fixture backend,
  2. a forward pass of an untrained SB3 PPO policy on the env observation space,
  3. the observation encoder invariants.

Nothing here optimises parameters: no ``learn()``, no optimiser step, no model
artefact, and the backend is ``test_fixture`` rather than the native simulator.
The output file therefore proves the wiring, not agent quality.
"""

from __future__ import annotations

import hashlib
import json
import platform
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import arena_env  # noqa: E402
from fixtures import FIXTURE_SOURCE, FixtureBackend  # noqa: E402


def _package_versions() -> dict[str, str]:
    versions = {"python": platform.python_version(), "platform": platform.platform()}
    for name in ("numpy", "torch", "gymnasium", "stable_baselines3", "onnx", "onnxruntime"):
        try:
            module = __import__(name)
        except ImportError:
            versions[name] = "MISSING"
        else:
            versions[name] = getattr(module, "__version__", "unknown")
    return versions


def _sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def _git_commit() -> str | None:
    try:
        out = subprocess.run(
            ["git", "-C", str(HERE), "rev-parse", "HEAD"],
            capture_output=True,
            text=True,
            check=False,
        )
    except OSError:
        return None
    return out.stdout.strip() or None if out.returncode == 0 else None


def check_environment_contract(steps: int = 200) -> dict:
    env = arena_env.ArenaCyclesEnv(FixtureBackend(), arena_env.EnvConfig(max_decision_steps=steps))
    observation, info = env.reset(seed=7)
    assert info["source"] == FIXTURE_SOURCE
    assert env.observation_space.contains(observation)
    returns = 0.0
    decisions = 0
    terminated = truncated = False
    while not (terminated or truncated):
        action = int(np.random.default_rng(decisions).integers(env.action_space.n))
        observation, reward, terminated, truncated, info = env.step(action)
        assert env.observation_space.contains(observation)
        returns += float(reward)
        decisions += 1
    env.close()
    return {"decision_steps": decisions, "return": returns, "truncated": bool(truncated)}


def check_untrained_policy_forward() -> dict:
    from stable_baselines3 import PPO

    env = arena_env.ArenaCyclesEnv(FixtureBackend(), arena_env.EnvConfig(max_decision_steps=10))
    # Constructing a model initialises weights at random (SB3 default) and does
    # not train. predict() is a forward pass only.
    model = PPO(
        "MlpPolicy",
        env,
        n_steps=8,
        batch_size=8,
        n_epochs=1,
        seed=0,
        device="cpu",
        verbose=0,
        policy_kwargs={"net_arch": [32, 32]},
    )
    observation, _ = env.reset(seed=0)
    actions = []
    for _ in range(5):
        action, _ = model.predict(observation, deterministic=True)
        actions.append(int(action))
        observation, _, _, _, _ = env.step(int(action))
    parameters = sum(p.numel() for p in model.policy.parameters())
    env.close()
    return {"parameters_untrained": int(parameters), "actions": actions, "training_performed": False}


def check_encoder_invariants() -> dict:
    backend = FixtureBackend()
    observation, _ = backend.reset(seed=0)
    vector = arena_env.encode_observation(observation)
    assert vector.shape == (arena_env.OBSERVATION_DIM,)
    assert np.all(np.isfinite(vector))
    assert float(vector.min()) >= -1.0 and float(vector.max()) <= 1.0
    return {"observation_dim": int(vector.shape[0])}


def run_checks() -> tuple[dict, list[str]]:
    """Run every check once and build the report. Shared with the smoke notebook."""
    results: dict[str, object] = {}
    failures: list[str] = []
    for name, check in (
        ("environment_contract", check_environment_contract),
        ("encoder_invariants", check_encoder_invariants),
        ("untrained_policy_forward", check_untrained_policy_forward),
    ):
        try:
            results[name] = check()
            results[name]["status"] = "pass"
        except Exception as error:  # noqa: BLE001 - reported, not swallowed
            results[name] = {"status": "fail", "error": f"{type(error).__name__}: {error}"}
            failures.append(name)

    report = {
        "generated_at": datetime.now(timezone.utc).isoformat(),
        "purpose": "pipeline smoke test; no training, no simulator validation",
        "training_performed": False,
        "backend": FIXTURE_SOURCE,
        "versions": _package_versions(),
        "sources": {
            "arena_env.py": _sha256(HERE / "arena_env.py"),
            "fixtures.py": _sha256(HERE / "fixtures.py"),
            "git_commit": _git_commit(),
        },
        "checks": results,
        "checks_passed": len(results) - len(failures),
        "checks_failed": len(failures),
    }
    return report, failures


def main() -> int:
    report, failures = run_checks()
    out_dir = HERE / "metrics"
    out_dir.mkdir(exist_ok=True)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    path = out_dir / f"smoke-{stamp}.json"
    path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))
    print(f"\nwritten: {path}")
    return 0 if not failures else 1


if __name__ == "__main__":
    raise SystemExit(main())
