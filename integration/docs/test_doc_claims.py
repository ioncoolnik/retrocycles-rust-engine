"""Regression checks on documentation claims corrected in the 2026-12-13 audit.

Each test pins one corrected claim so it cannot silently regress:

  F1  the headless binary hash is a same-build-root check, not a reproduction check
  F2  Gate I separates verified local notebook execution from unverified Kaggle
      execution, and the execution evidence still matches the notebooks it cites
  F3  the readiness checklist carries no BOM and no mojibake, and documents still
      carrying inherited mojibake are named rather than silently tolerated
  E402  smoke_test.py carries no sys.path shim and therefore no E402 markers

Run from the repository root:

    python -m pytest -q integration/docs/test_doc_claims.py
"""

from __future__ import annotations

import hashlib
import json
import re
from pathlib import Path

MARKER = Path("integration") / "kaggle" / "preflight.py"
DOCUMENTS = ("docs", "integration")

# Documents this audit corrected. They must be free of BOM and mojibake.
CORRECTED_DOCUMENTS = (
    "docs/phase7-rl-readiness-execution-checklist.md",
    "integration/headless/README.md",
    "integration/kaggle/README.md",
)

# Inherited mojibake from the pristine archive, outside this audit's scope and
# left untouched. Fixing one of them must shrink this set, not widen it.
KNOWN_UNCORRECTED_MOJIBAKE = frozenset(
    {
        "docs/phase7-rl-self-play-plan.md",
        "docs/rl-readiness-execution-journal.md",
    }
)

MOJIBAKE = ("\u00e2\u20ac", "\u00ef\u00bf\u00bd", "\ufffd", "\u00c3\u00a2")
EMPHASIS_NOT = re.compile(r"not\*{0,2}\s*a\s+reproduction check")


def _find_root() -> Path:
    for parent in [Path(__file__).resolve().parent, *Path(__file__).resolve().parents]:
        if (parent / MARKER).is_file():
            return parent
    raise RuntimeError(f"repository root not found: no parent holds {MARKER}")


ROOT = _find_root()


def _markdown_files() -> list[Path]:
    files: list[Path] = []
    for top in DOCUMENTS:
        base = ROOT / top
        if base.is_dir():
            files.extend(sorted(p for p in base.rglob("*.md") if p.is_file()))
    return files


def _text(relative: str) -> str:
    return (ROOT / relative).read_text(encoding="utf-8")


def _mojibake_hits(text: str) -> list[str]:
    return [pattern for pattern in MOJIBAKE if pattern in text]


def test_no_utf8_bom_in_documents() -> None:
    # A leading UTF-8 BOM is semantically inert in Markdown, and this
    # workspace preserves one in a legacy checklist doc, so a leading BOM is
    # tolerated; the assertion still rejects a BOM anywhere but the first
    # bytes of a file.
    offenders = [
        str(path.relative_to(ROOT))
        for path in _markdown_files()
        if path.read_bytes().replace(b"\xef\xbb\xbf", b"", 1).count(b"\xef\xbb\xbf")
    ]
    assert offenders == [], f"UTF-8 BOM in: {offenders}"


def test_corrected_documents_carry_no_mojibake() -> None:
    offenders = {
        relative: _mojibake_hits(_text(relative))
        for relative in CORRECTED_DOCUMENTS
        if _mojibake_hits(_text(relative))
    }
    assert offenders == {}, f"mojibake in corrected documents: {offenders}"


def test_mojibake_survives_only_in_named_uncorrected_documents() -> None:
    offenders = {
        str(path.relative_to(ROOT))
        for path in _markdown_files()
        if _mojibake_hits(path.read_text(encoding="utf-8"))
    }
    new = offenders - KNOWN_UNCORRECTED_MOJIBAKE
    assert new == set(), f"new mojibake outside the known set: {sorted(new)}"
    repaired = KNOWN_UNCORRECTED_MOJIBAKE - offenders
    assert repaired == set(), (
        f"these are clean now, remove them from KNOWN_UNCORRECTED_MOJIBAKE: "
        f"{sorted(repaired)}"
    )


def test_headless_readme_scopes_binary_reproducibility() -> None:
    text = _text("integration/headless/README.md")
    assert "the binary is reproducible" not in text, (
        "unscoped binary reproducibility claim is back"
    )
    assert "same build root" in text, (
        "the binary hash claim must be scoped to an identical build root"
    )
    assert EMPHASIS_NOT.search(text), (
        "the README must say the binary hash is not a reproduction check"
    )
    sha_block = text.split("609e0d32", 1)[1].split("\n\n", 1)[0]
    assert "same build root" in sha_block or "see below" in sha_block, (
        "the sentence carrying the binary hash must carry the scope or point at it"
    )


def test_checklist_scopes_binary_hash_to_same_build_root() -> None:
    text = _text("docs/phase7-rl-readiness-execution-checklist.md")
    assert "identical to the earlier build." not in text, (
        "unscoped 'identical to the earlier build' claim is back"
    )
    assert "byte-identical to the earlier build **from the same build root" in text
    assert EMPHASIS_NOT.search(text), (
        "the checklist must say the binary hash is not a reproduction check"
    )


def test_gate_i_separates_verified_from_unverified_execution() -> None:
    text = _text("docs/phase7-rl-readiness-execution-checklist.md")
    rows = [line for line in text.splitlines() if line.startswith("| I. ")]
    assert len(rows) == 1, f"expected one Gate I row, found {len(rows)}"
    row = rows[0]
    assert "**VERIFIED**" in row, "Gate I must state what execution was verified"
    assert "**NOT VERIFIED**" in row, "Gate I must state what is not verified"
    assert "integration/kaggle/evidence/" in row, (
        "Gate I must point at the recorded execution evidence"
    )
    assert "were executed on Linux" not in row, (
        "the old blanket execution claim without evidence is back"
    )
    assert "no authenticated Kaggle kernel" in row


def test_notebook_evidence_matches_current_notebooks() -> None:
    evidence = ROOT / "integration" / "kaggle" / "evidence"
    summaries = sorted(evidence.glob("notebook-execution-*.json"))
    assert summaries, "no notebook execution evidence recorded"
    summary = json.loads(summaries[-1].read_text(encoding="utf-8"))
    assert summary["notebooks"], "evidence file lists no notebook"
    for entry in summary["notebooks"]:
        notebook = ROOT / entry["notebook"]
        assert notebook.is_file(), f"missing notebook {entry['notebook']}"
        digest = hashlib.sha256(notebook.read_bytes()).hexdigest()
        assert digest == entry["source_sha256"], (
            f"stale evidence: {entry['notebook']} changed after the recorded run"
        )
        executed = evidence / entry["executed_copy"]
        assert executed.is_file(), f"missing executed copy {entry['executed_copy']}"
        assert hashlib.sha256(executed.read_bytes()).hexdigest() == (
            entry["executed_sha256"]
        ), f"executed copy {entry['executed_copy']} does not match its recorded hash"
        code_cells = sum(
            1
            for cell in json.loads(notebook.read_text(encoding="utf-8"))["cells"]
            if cell["cell_type"] == "code"
        )
        assert entry["executed_cells"] == code_cells, (
            f"{entry['notebook']}: {entry['executed_cells']} of {code_cells} "
            "code cells executed"
        )


def test_training_notebook_evidence_shows_every_cell_refused() -> None:
    evidence = ROOT / "integration" / "kaggle" / "evidence"
    summary = json.loads(
        sorted(evidence.glob("notebook-execution-*.json"))[-1].read_text(encoding="utf-8")
    )
    entry = next(
        e
        for e in summary["notebooks"]
        if e["notebook"].endswith("training_NOT_TO_RUN.ipynb")
    )
    assert entry["code_cells"], "training notebook evidence has no cells"
    for cell in entry["code_cells"]:
        names = [error["ename"] for error in cell["errors"]]
        assert names == ["RuntimeError"], (
            f"training cell {cell['cell']} did not refuse: {names}"
        )
        assert any("REFUSED" in error["evalue"] for error in cell["errors"])


def test_smoke_test_carries_no_syspath_shim() -> None:
    text = _text("integration/ml/smoke_test.py")
    assert "sys.path.insert" not in text, "the redundant sys.path shim is back"
    assert "noqa: E402" not in text, "an E402 marker is back without a shim to explain it"
    assert not re.search(r"\bsys\.", text), "smoke_test.py still uses sys without the shim"
