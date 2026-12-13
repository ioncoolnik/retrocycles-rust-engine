# Kaggle preflight (no training)

This directory contains an uploadable environment preflight, not an RL runner.
It deliberately fails closed when a genuine accepted DATASET or a native,
parity-validated Retrocycles simulator is absent. It does not use the Rust
`examples/headless.rs` toy world as a substitute for native Retrocycles rules.

## Local inputs

In Kaggle, add the repository as a notebook input or clone it into
`/kaggle/working/retrocycles-rust-engine`. Mount an accepted dataset as a Kaggle
input and set `RETROCYCLES_DATASET_DIR` to its directory. A future native
simulation runner may be supplied with `RETROCYCLES_NATIVE_SIMULATOR`; the
preflight only reports that binary's presence because no stable simulator CLI
or output contract exists yet.

Run the notebook `phase7_readiness_preflight.ipynb` or:

```bash
python integration/kaggle/preflight.py --repo-root . --json
python integration/kaggle/preflight.py --repo-root . --dataset-dir /kaggle/input/<dataset> --json
```

If Cargo is available, the script uses the existing `dataset validate <dir>
--json` command. It never builds or rewrites datasets. The notebook installs a
minimal stable Rust toolchain using the official rustup installer if Cargo is
missing, then builds only the dataset CLI with `--locked`. This follows the
[official Rust install guide](https://rust-lang.org/install) and Cargo's
[documented lockfile behavior](https://doc.rust-lang.org/cargo/commands/cargo-build.html).
Build the CLI separately with:

```bash
cargo build --manifest-path integration/bridge/Cargo.toml --release --bin dataset --locked
```

The notebook checks CPU, RAM, optional GPU/PyTorch availability, dataset status,
Rust replay/build capability, simulator availability and checkpoint file I/O.
The checkpoint test writes only a small test object under `/kaggle/working`; it
is not a model checkpoint and performs no optimizer steps. The final report remains
`BLOCKED` until all project gates are backed by genuine evidence.

No Kaggle credential, token, private dataset or external artifact is uploaded
by these scripts. Kaggle API authentication and remote artifact retrieval are
not assumed. A user must attach authorized datasets as notebook inputs.

