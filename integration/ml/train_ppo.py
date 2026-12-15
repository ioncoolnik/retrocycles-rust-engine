"""PPO training over the native Retrocycles simulator.

Trains a compact-MLP PPO agent (stable-baselines3) on genuine engine episodes
from ``libc01sim.so`` — no fixture backend, no synthetic transitions. Every
run writes:

* ``checkpoints/`` — SB3 checkpoints (``--checkpoint-freq`` steps) for
  resume, plus the final model ``ppo-arena/final-model.zip``;
* ``monitor.csv`` — per-episode reward/length log (SB3 Monitor);
* ``eval/eval-report.json`` — the held-out evaluation report
  (:mod:`evaluate_policies`) with the freshly trained model;
* ``metadata.json`` — everything needed to reproduce the run: seed, git
  commit, library digests, hyper-parameters, wall time and versions.

Resume: pass ``--resume checkpoints/rl-model_<n>_steps.zip`` to continue from
a checkpoint with its replay buffers intact.

On this project's ABI, one process holds one engine world; the training env
is therefore single-env and vectorised with ``DummyVecEnv``.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import platform
import subprocess
import time
from pathlib import Path

import gymnasium as gym
import numpy as np
from stable_baselines3 import PPO
from stable_baselines3.common.callbacks import CheckpointCallback
from stable_baselines3.common.monitor import Monitor
from stable_baselines3.common.utils import set_random_seed

import arena_env
from arena_native import NativeBackend, NativeSim, SimConfig


def file_digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def git_commit() -> str | None:
    try:
        return subprocess.run(
            ["git", "rev-parse", "HEAD"],
            capture_output=True,
            text=True,
            check=True,
            cwd=Path(__file__).resolve().parents[2],
        ).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def make_training_env(seed: int, cycles: int):
    """Single-env wrapper: the sim ABI owns one engine world per process."""
    sim = NativeSim(SimConfig(cycle_count=cycles), seed=seed)
    backend = NativeBackend(sim, agent=0)
    env = arena_env.ArenaCyclesEnv(backend)
    return Monitor(env)


class VariadicCyclesEnv(gym.Env):
    """Samples the cycle count per episode so one policy meets 2..N opponents.

    The native ABI owns one engine world per process, so a different opponent
    count means closing the current world and building a fresh one. Episode
    seeds come from their own stream, independent of the policy seed.
    """

    metadata = {"render_modes": []}

    def __init__(self, seed: int, min_cycles: int, max_cycles: int):
        if min_cycles < 2 or max_cycles < min_cycles:
            raise ValueError("need 2 <= min_cycles <= max_cycles")
        self._rng = np.random.default_rng(np.random.SeedSequence(seed))
        self._min_cycles = min_cycles
        self._max_cycles = max_cycles
        self.last_cycles = min_cycles
        self._env = make_training_env(seed, min_cycles)
        self.action_space = self._env.action_space
        self.observation_space = self._env.observation_space

    def reset(self, *, seed: int | None = None, options: dict | None = None):
        super().reset(seed=seed)
        cycles = int(self._rng.integers(self._min_cycles, self._max_cycles + 1))
        self.last_cycles = cycles
        episode_seed = (
            int(seed) if seed is not None else int(self._rng.integers(0, 2**31 - 1))
        )
        self._env.close()
        self._env = make_training_env(episode_seed, cycles)
        return self._env.reset(seed=episode_seed)

    def step(self, action):
        return self._env.step(action)

    def close(self):
        if self._env is not None:
            self._env.close()
            self._env = None


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--total-steps", type=int, default=200_000)
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--cycles", type=int, default=2,
                        help="cycles per episode (agent + opponents), or the minimum when "
                             "--cycles-max is larger")
    parser.add_argument("--cycles-max", type=int, default=None,
                        help="sample the cycle count uniformly in [--cycles, --cycles-max] "
                             "per episode instead of fixing it")
    parser.add_argument("--out", type=Path, default=Path("runs/ppo-arena"), help="run directory")
    parser.add_argument("--checkpoint-freq", type=int, default=50_000)
    parser.add_argument("--eval-seeds", type=int, nargs="*", default=None,
                        help="held-out seeds; default is evaluate_policies.DEFAULT_EVAL_SEEDS")
    parser.add_argument("--n-steps", type=int, default=2048, help="PPO rollout length")
    parser.add_argument("--batch-size", type=int, default=256)
    parser.add_argument("--learning-rate", type=float, default=3e-4)
    parser.add_argument("--resume", type=Path, default=None,
                        help="a checkpoint .zip to continue from")
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "checkpoints").mkdir(exist_ok=True)
    (args.out / "eval").mkdir(exist_ok=True)

    sim_lib = Path(__import__("arena_native").library_path())
    set_random_seed(args.seed)

    started = time.time()
    variadic = args.cycles_max is not None and args.cycles_max > args.cycles
    if variadic:
        env = VariadicCyclesEnv(args.seed, args.cycles, args.cycles_max)
    else:
        env = make_training_env(args.seed, args.cycles)
    if args.resume is not None:
        model = PPO.load(args.resume, env=env, seed=args.seed)
        print(f"resumed from {args.resume}")
    else:
        model = PPO(
            "MlpPolicy",
            env,
            seed=args.seed,
            n_steps=args.n_steps,
            batch_size=args.batch_size,
            learning_rate=args.learning_rate,
            policy_kwargs={"net_arch": [64, 64]},
            verbose=1,
        )
    checkpoint_cb = CheckpointCallback(
        save_freq=max(args.checkpoint_freq, args.n_steps),
        save_path=str(args.out / "checkpoints"),
        name_prefix="rl-model",
    )
    model.learn(total_timesteps=args.total_steps, callback=checkpoint_cb, progress_bar=False)
    final_path = args.out / "final-model.zip"
    model.save(final_path)

    # Held-out evaluation on fresh simulator seeds.
    import evaluate_policies

    eval_seeds = tuple(args.eval_seeds) if args.eval_seeds else evaluate_policies.DEFAULT_EVAL_SEEDS
    eval_cycles = list(range(args.cycles, (args.cycles_max or args.cycles) + 1))
    reports = {}
    report_paths = {}
    for cycles in eval_cycles:
        report = evaluate_policies.run_evaluation(
            model=model, seeds=eval_seeds, cycles=cycles
        )
        name = "eval-report.json" if cycles == eval_cycles[0] else f"eval-report-cycles{cycles}.json"
        (args.out / "eval" / name).write_text(json.dumps(report, indent=2))
        reports[cycles] = report
        report_paths[str(cycles)] = f"eval/{name}"

    metadata = {
        "algorithm": "PPO",
        "policy": "MlpPolicy",
        "net_arch": [64, 64],
        "total_steps": args.total_steps,
        "seed": args.seed,
        "cycles": args.cycles,
        "cycles_max": args.cycles_max,
        "cycles_sampling": (
            f"uniform[{args.cycles},{args.cycles_max}] per episode" if variadic else None
        ),
        "hyperparameters": {
            "n_steps": args.n_steps,
            "batch_size": args.batch_size,
            "learning_rate": args.learning_rate,
        },
        "resumed_from": str(args.resume) if args.resume else None,
        "simulator": {
            "library": str(sim_lib),
            "sha256": file_digest(sim_lib),
        },
        "git_commit": git_commit(),
        "eval_seeds": list(eval_seeds),
        "eval_reports": report_paths,
        "started_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(started)),
        "wall_seconds": round(time.time() - started, 1),
        "python": platform.python_version(),
        "numpy": np.__version__,
        "torch": __import__("torch").__version__,
        "stable_baselines3": __import__("stable_baselines3").__version__,
    }
    (args.out / "metadata.json").write_text(json.dumps(metadata, indent=2))

    for cycles, cycles_report in reports.items():
        print(f"cycles={cycles}")
        print(evaluate_policies.summarise(cycles_report))
    print(f"model: {final_path}")
    print(f"metadata: {args.out / 'metadata.json'}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
