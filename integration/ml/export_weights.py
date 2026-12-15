"""Export a selected PPO checkpoint to the RCW1 binary weight format for Rust.

Writes the exact float32 tensors of the shared 64-64 tanh MLP body plus the
action head, and a golden-vector file (observations and greedy argmax actions
from real dev episodes) that the Rust loader test replays bit-for-bit.
Interface parity with the Python evaluation path (greedy argmax) is the whole
point; see docs/rust-inference-integration-design.md.
"""

from __future__ import annotations

import argparse
import json
import struct
from pathlib import Path

import numpy as np
from stable_baselines3 import PPO
from torch import nn

FORMAT_VERSION = 1
MAGIC = b"RCW1"


def policy_tensors(model: PPO) -> dict[str, np.ndarray]:
    """Extract w1/b1/w2/b2/w3/b3 from a shared 64-64 MlpPolicy."""
    body = model.policy.mlp_extractor.policy_net
    head = model.policy.action_net
    linears = [m for m in body if isinstance(m, nn.Linear)]
    if len(linears) != 2 or not isinstance(head, nn.Linear):
        raise ValueError(f"unexpected policy shape: {body} / {head}")
    w1, w2 = (l.weight.detach().cpu().numpy() for l in linears)
    b1, b2 = (l.bias.detach().cpu().numpy() for l in linears)
    w3 = head.weight.detach().cpu().numpy()
    b3 = head.bias.detach().cpu().numpy()
    return {"w1": w1.T, "b1": b1, "w2": w2.T, "b2": b2, "w3": w3.T, "b3": b3}


def serialize(t: dict[str, np.ndarray]) -> bytes:
    obs_dim, hidden = t["w1"].shape
    hidden2, actions = t["w3"].shape
    if t["w2"].shape != (hidden, hidden2):
        raise ValueError("hidden dims disagree between w1 and w3")
    parts = [MAGIC, struct.pack("<IIII", FORMAT_VERSION, obs_dim, hidden, actions)]
    for name in ("w1", "b1", "w2", "b2", "w3", "b3"):
        parts.append(np.ascontiguousarray(t[name], dtype="<f4").tobytes())
    return b"".join(parts)


def golden_vectors(model: PPO, n_episodes: int = 5) -> dict:
    import arena_env
    import evaluate_policies as ep

    vectors = []
    for seed in ep.DEFAULT_EVAL_SEEDS[:n_episodes]:
        from arena_native import NativeSim, SimConfig
        sim = NativeSim(SimConfig(cycle_count=5), seed=seed)
        try:
            backend = ep.NativeBackend(sim, agent=0, opponents="planner")
            mapping, _info = backend.reset(seed=seed)
            for step in range(60):
                encoded = arena_env.encode_observation(mapping, 4)
                action, _ = model.predict(encoded, deterministic=True)
                vectors.append({"observation": encoded.tolist(),
                                "action": int(action)})
                mapping, _reward, done, trunc, _info = backend.step(
                    arena_env.ACTION_TO_TURN[int(action)])
                if done or trunc:
                    break
        finally:
            sim.close()
    return {
        "format_version": FORMAT_VERSION,
        "note": "greedy argmax actions from the real checkpoint; Rust must match",
        "vectors": vectors,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkpoint")
    parser.add_argument("--out", required=True)
    parser.add_argument("--golden", default=None)
    args = parser.parse_args()

    model = PPO.load(args.checkpoint)
    tensors = policy_tensors(model)
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(serialize(tensors))

    if args.golden:
        Path(args.golden).write_text(json.dumps(golden_vectors(model)) + "\n")

    obs_dim, hidden = tensors["w1"].shape
    print(f"wrote {out}: obs={obs_dim} hidden={hidden} "
          f"actions={tensors['w3'].shape[1]} bytes={out.stat().st_size}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
