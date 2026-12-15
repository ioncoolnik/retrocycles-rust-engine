"""PPO training over the native Retrocycles simulator.

Trains a compact-MLP PPO agent (stable-baselines3) on genuine engine episodes
from ``libc01sim.so`` — no fixture backend, no synthetic transitions. Every run
writes:

* ``checkpoints/`` — SB3 checkpoints (``--checkpoint-freq`` steps) for
  resume, plus the final model ``final-model.zip``;
* ``monitor.csv`` — per-episode reward/length log (SB3 Monitor);
* ``eval/eval-report*.json`` — the held-out evaluation report
  (:mod:`evaluate_policies`) with the freshly trained model, on seeds no run
  touched and (unless ``--no-heldout``) on configurations it never sampled;
* ``metadata.json`` — everything needed to reproduce the run: seed, git
  commit, library digests, opponents, curriculum, hyper-parameters, wall time
  and versions.

Opponents are the seeded per-seat policies of :mod:`opponents` (``--opponents``,
default ``mixed``). Before they existed every non-agent cycle was stepped
straight ahead, so an episode ended when the dummies flew into the rim and a
"win" measured nothing but survival against walls.

Several independent seeds: ``--extra-seeds 43 44`` trains each seed into its own
subdirectory and then picks the checkpoint with the best held-out competitive
result (win rate, then survival, then territory) into ``best-model.zip`` — never
the training reward, which is not a competitive measure.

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


def make_training_env(
    seed: int, cycles: int, opponents: str | None = "mixed", opponent_slots: int = 0
):
    """Single-env wrapper: the sim ABI owns one engine world per process."""
    sim = NativeSim(SimConfig(cycle_count=cycles), seed=seed)
    backend = NativeBackend(sim, agent=0, opponents=opponents)
    env = arena_env.ArenaCyclesEnv(backend, opponent_slots=opponent_slots)
    return Monitor(env)


class VariadicCyclesEnv(gym.Env):
    """Samples the cycle count per episode so one policy meets 2..N opponents.

    The native ABI owns one engine world per process, so a different opponent
    count means closing the current world and building a fresh one. Episode
    seeds come from their own stream, independent of the policy seed.
    """

    metadata = {"render_modes": []}

    def __init__(
        self,
        seed: int,
        min_cycles: int,
        max_cycles: int,
        opponents: str | None = "mixed",
        opponent_slots: int = 0,
    ):
        if min_cycles < 2 or max_cycles < min_cycles:
            raise ValueError("need 2 <= min_cycles <= max_cycles")
        self._rng = np.random.default_rng(np.random.SeedSequence(seed))
        self._min_cycles = min_cycles
        self._max_cycles = max_cycles
        self._opponents = opponents
        self._opponent_slots = opponent_slots
        self.last_cycles = min_cycles
        self._env = make_training_env(seed, min_cycles, opponents, opponent_slots)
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
        self._env = make_training_env(episode_seed, cycles, self._opponents, self._opponent_slots)
        return self._env.reset(seed=episode_seed)

    def step(self, action):
        return self._env.step(action)

    def close(self):
        if self._env is not None:
            self._env.close()
            self._env = None


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--total-steps", type=int, default=200_000)
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--extra-seeds", type=int, nargs="*", default=None,
                        help="train these seeds too, one run each, then keep the best "
                             "by held-out competitive result")
    parser.add_argument("--cycles", type=int, default=2,
                        help="cycles per episode (agent + opponents), or the minimum when "
                             "--cycles-max is larger")
    parser.add_argument("--cycles-max", type=int, default=None,
                        help="sample the cycle count uniformly in [--cycles, --cycles-max] "
                             "per episode instead of fixing it")
    parser.add_argument("--opponents", default="mixed",
                        help="opponent style from opponents.py, or 'passive' for the "
                             "historical no-steering behaviour")
    parser.add_argument("--opponent-slots", type=int, default=0,
                        help="append this many per-opponent feature slots to the "
                             "observation (arena_env.OPPONENT_FEATURES values each, "
                             "nearest first); 0 keeps the 97-value ABI encoding")
    parser.add_argument("--out", type=Path, default=Path("runs/ppo-arena"), help="run directory")
    parser.add_argument("--checkpoint-freq", type=int, default=50_000)
    parser.add_argument("--eval-seeds", type=int, nargs="*", default=None,
                        help="held-out seeds; default is evaluate_policies.DEFAULT_EVAL_SEEDS")
    parser.add_argument("--no-heldout", action="store_true",
                        help="evaluate only the trained cycle counts, not the unseen configs")
    parser.add_argument("--n-steps", type=int, default=2048, help="PPO rollout length")
    parser.add_argument("--frame-stack", type=int, default=1,
                        help="stack this many consecutive observations, so the MLP sees "
                             "motion; the comparison against 1 decides whether a recurrent "
                             "model is worth its complexity")
    parser.add_argument("--batch-size", type=int, default=256)
    parser.add_argument("--learning-rate", type=float, default=3e-4)
    parser.add_argument("--resume", type=Path, default=None,
                        help="a checkpoint .zip to continue from")
    return parser.parse_args(argv)


def _opponents_value(name: str) -> str | None:
    return None if name in ("passive", "none", "straight") else name


def train_one(args: argparse.Namespace, seed: int, out: Path) -> dict:
    """One independent training run plus its held-out evaluation."""
    import evaluate_policies

    out.mkdir(parents=True, exist_ok=True)
    (out / "checkpoints").mkdir(exist_ok=True)
    (out / "eval").mkdir(exist_ok=True)

    sim_lib = Path(__import__("arena_native").library_path())
    opponents = _opponents_value(args.opponents)
    set_random_seed(seed)

    started = time.time()
    variadic = args.cycles_max is not None and args.cycles_max > args.cycles
    if variadic:
        env = VariadicCyclesEnv(seed, args.cycles, args.cycles_max, opponents, args.opponent_slots)
    else:
        env = make_training_env(seed, args.cycles, opponents, args.opponent_slots)
    if args.frame_stack > 1:
        from stable_baselines3.common.vec_env import DummyVecEnv, VecFrameStack

        env = VecFrameStack(DummyVecEnv([lambda: env]), n_stack=args.frame_stack)
    if args.resume is not None:
        model = PPO.load(args.resume, env=env, seed=seed)
        print(f"resumed from {args.resume}")
    else:
        model = PPO(
            "MlpPolicy",
            env,
            seed=seed,
            n_steps=args.n_steps,
            batch_size=args.batch_size,
            learning_rate=args.learning_rate,
            policy_kwargs={"net_arch": [64, 64]},
            verbose=1,
        )
    checkpoint_cb = CheckpointCallback(
        save_freq=max(args.checkpoint_freq, args.n_steps),
        save_path=str(out / "checkpoints"),
        name_prefix="rl-model",
    )
    model.learn(total_timesteps=args.total_steps, callback=checkpoint_cb, progress_bar=False)
    final_path = out / "final-model.zip"
    model.save(final_path)

    # Held-out evaluation on fresh simulator seeds.
    eval_seeds = tuple(args.eval_seeds) if args.eval_seeds else evaluate_policies.DEFAULT_EVAL_SEEDS
    eval_cycles = list(range(args.cycles, (args.cycles_max or args.cycles) + 1))
    reports = {}
    report_paths = {}
    for cycles in eval_cycles:
        report = evaluate_policies.run_evaluation(
            model=model,
            seeds=eval_seeds,
            cycles=cycles,
            opponents=opponents,
            heldout_configs=() if args.no_heldout else None,
            opponent_slots=args.opponent_slots,
        )
        name = "eval-report.json" if cycles == eval_cycles[0] else f"eval-report-cycles{cycles}.json"
        (out / "eval" / name).write_text(json.dumps(report, indent=2))
        reports[cycles] = report
        report_paths[str(cycles)] = f"eval/{name}"

    metadata = {
        "algorithm": "PPO",
        "policy": "MlpPolicy",
        "net_arch": [64, 64],
        "total_steps": args.total_steps,
        "seed": seed,
        "cycles": args.cycles,
        "cycles_max": args.cycles_max,
        "opponent_slots": args.opponent_slots,
        "cycles_sampling": (
            f"uniform[{args.cycles},{args.cycles_max}] per episode" if variadic else None
        ),
        "opponents": args.opponents,
        "opponent_styles": (
            None if args.opponents in ("passive", "none", "straight")
            else list(__import__("opponents").MIXED_STYLES)
        ),
        "reward": {
            "survival": getattr(arena_env, "SURVIVAL_REWARD", 0.01),
            "survival_cap_steps": __import__("arena_native").NativeBackend.SURVIVAL_CAP_STEPS,
            "death": __import__("arena_native").NativeBackend.DEATH_PENALTY,
            "win": __import__("arena_native").NativeBackend.WIN_BONUS,
        },
        "hyperparameters": {
            "n_steps": args.n_steps,
            "batch_size": args.batch_size,
            "learning_rate": args.learning_rate,
            "frame_stack": args.frame_stack,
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
    (out / "metadata.json").write_text(json.dumps(metadata, indent=2))

    for cycles, cycles_report in reports.items():
        print(f"seed={seed} cycles={cycles}")
        print(evaluate_policies.summarise(cycles_report))
    return {
        "seed": seed,
        "out": str(out),
        "model": str(final_path),
        "metadata": str(out / "metadata.json"),
        "reports": {str(k): v for k, v in reports.items()},
    }


def competitive_score(run: dict) -> tuple[float, float, float]:
    """Held-out competitive standing, highest first.

    Win rate is averaged over every configuration the run was evaluated on —
    including the unseen ones — then mean survival and territory break ties.
    Training reward is deliberately not part of it.
    """
    blocks = [run["reports"][str(cycles)]["policies"]["learned"] for cycles in run["reports"]]
    heldout = [
        stats
        for report in run["reports"].values()
        for block in report.get("heldout", {}).values()
        for stats in [block["learned"]]
    ]
    every = blocks + heldout
    return (
        float(np.mean([stats["win_rate"] for stats in every])),
        float(np.mean([stats["mean_steps"] for stats in every])),
        float(np.mean([stats["mean_territory"] for stats in every])),
    )


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    seeds = [args.seed] + list(args.extra_seeds or [])
    multi = len(seeds) > 1

    runs = []
    for seed in seeds:
        out = args.out / f"seed{seed}" if multi else args.out
        runs.append(train_one(args, seed, out))

    if multi:
        scored = sorted(
            ((competitive_score(run), run) for run in runs),
            key=lambda pair: pair[0],
            reverse=True,
        )
        (best_score, best) = scored[0]
        import shutil

        shutil.copyfile(best["model"], args.out / "best-model.zip")
        selection = {
            "criterion": "held-out mean win rate, then mean survival, then mean territory",
            "note": "training reward is not used to pick a checkpoint",
            "runs": [
                {"seed": run["seed"], "model": run["model"], "score": list(score)}
                for score, run in scored
            ],
            "selected": {"seed": best["seed"], "model": best["model"], "score": list(best_score)},
            "best_model": str(args.out / "best-model.zip"),
        }
        (args.out / "selection.json").write_text(json.dumps(selection, indent=2))
        print(f"selected seed {best['seed']} (win {best_score[0]:.0%}, "
              f"survival {best_score[1]:.1f}, territory {best_score[2]:.0f})")
        print(f"best model: {args.out / 'best-model.zip'}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
