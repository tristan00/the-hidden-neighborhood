import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import corpus


def test_corpus_holdout_clean_and_stratified() -> None:
    rows = corpus.build_corpus()
    assert len(rows) == 160
    regions = {r["region"] for r in rows}
    assert len(regions) == 8
    n_bench = sum(1 for r in rows if r["split"] == "benchmark")
    assert n_bench == 48
