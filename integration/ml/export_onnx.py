"""Export-parity check for the policy network interface. NO training.

Builds a small MLP with fixed random weights (``torch.manual_seed``), exports it
to ONNX, runs the same inputs through onnxruntime and compares outputs. This
proves the export/inference path only: the weights are untrained and the file
written is an interface artefact, never a policy.
"""

from __future__ import annotations

import json
from datetime import datetime, timezone
from pathlib import Path

import numpy as np
import onnx
import onnxruntime as ort
import torch

HERE = Path(__file__).resolve().parent
OBSERVATION_DIM = 97
ACTIONS = 3
TOLERANCE = 1e-5


class PolicyNet(torch.nn.Module):
    def __init__(self, observation_dim: int = OBSERVATION_DIM, actions: int = ACTIONS):
        super().__init__()
        self.body = torch.nn.Sequential(
            torch.nn.Linear(observation_dim, 32),
            torch.nn.Tanh(),
            torch.nn.Linear(32, 32),
            torch.nn.Tanh(),
            torch.nn.Linear(32, actions),
        )

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        return self.body(x)


def main() -> int:
    torch.manual_seed(0)
    net = PolicyNet().eval()
    sample = torch.rand(4, OBSERVATION_DIM, dtype=torch.float32) * 2.0 - 1.0

    out_dir = HERE / "artifacts"
    out_dir.mkdir(exist_ok=True)
    onnx_path = out_dir / "policy-interface-untrained.onnx"
    torch.onnx.export(
        net,
        sample,
        onnx_path,
        input_names=["observation"],
        output_names=["logits"],
        opset_version=17,
        dynamic_axes={"observation": {0: "batch"}, "logits": {0: "batch"}},
    )
    onnx.checker.check_model(onnx.load(onnx_path))

    with torch.no_grad():
        torch_out = net(sample).numpy()
    session = ort.InferenceSession(str(onnx_path), providers=["CPUExecutionProvider"])
    ort_out = session.run(["logits"], {"observation": sample.numpy()})[0]

    max_abs_diff = float(np.max(np.abs(torch_out - ort_out)))
    report = {
        "generated_at": datetime.now(timezone.utc).isoformat(),
        "purpose": "ONNX export/inference parity for the policy interface",
        "training_performed": False,
        "weights": "untrained (torch.manual_seed(0)); interface artefact only",
        "opset": 17,
        "tolerance": TOLERANCE,
        "max_abs_diff": max_abs_diff,
        "parity_pass": max_abs_diff <= TOLERANCE,
        "parameters_untrained": int(sum(p.numel() for p in net.parameters())),
        "onnx_sha256": __import__("hashlib").sha256(onnx_path.read_bytes()).hexdigest(),
        "onnx_bytes": onnx_path.stat().st_size,
    }
    (HERE / "metrics").mkdir(exist_ok=True)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    path = HERE / "metrics" / f"onnx-parity-{stamp}.json"
    path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0 if report["parity_pass"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
