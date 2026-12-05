import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import corpus
import run as eval_run


def test_corpus_holdout_clean_and_stratified() -> None:
    rows = corpus.build_corpus()
    assert len(rows) == 160
    regions = {r["region"] for r in rows}
    assert len(regions) == 8
    n_bench = sum(1 for r in rows if r["split"] == "benchmark")
    assert n_bench == 48


def test_default_corpus_20_and_modes() -> None:
    rows = json.loads(eval_run.DEFAULT_CORPUS.read_text(encoding="utf-8"))
    assert len(rows) == 20
    assert eval_run.DEFAULT_VLM.exists()
    modes = eval_run.build_modes([{"id": "s"}], [{"id": "a"}], [{"id": "i"}], [{"id": "c"}])
    assert set(modes) == {"street", "aerial", "interior", "coherence"}
    assert modes["street"]["extractors"] == eval_run.STREET_EXTRACTORS
    assert modes["aerial"]["extractors"] == eval_run.AERIAL_EXTRACTORS
    assert modes["interior"]["extractors"] == eval_run.INTERIOR_EXTRACTORS


def _sample_by_mode() -> dict[str, list[dict]]:
    street_cv = {k: {"val": 0.5} for k in eval_run.STREET_EXTRACTORS}
    street_cv["embed"] = {"dino_cos": 0.2, "siglip_cos": 0.6, "zero_shot": {"wall_material": {"match": True}}}
    street_cv["streetclip"] = {"cos": 0.65, "zero_shot": {"surface_feel": {"match": False}}}
    street_cv["place_pulse"] = {"mae": 2.0, "per_axis": {"lively": {"real": 6.0, "render": 4.0, "delta": -2.0}}}
    street_cv["detect_open"] = {"presence_f1": 0.5}
    aerial_cv = {k: {"mean_iou": 0.4, "dino_cos": 0.3} for k in eval_run.AERIAL_EXTRACTORS}
    interior_cv = {k: {"top_label": "wood"} for k in eval_run.INTERIOR_EXTRACTORS}
    interior_cv["room_cls"] = {"top_label": "kitchen"}
    interior_cv["home_decor"] = {"zero_shot": {"interior_style": {"plain basic unfurnished 3d room": 0.2}}}
    return {
        "street": [{"id": "s1", "score": 0.6, "cv_metrics": street_cv, "vlm_tier1": {"street_diff": {"parsed": {"geometry_score": 3, "appearance_score": 3, "overall_score": 3, "defect_tags": []}}}}],
        "aerial": [{"id": "a1", "score": 0.7, "cv_metrics": aerial_cv, "vlm_tier1": {"aerial_diff": {"parsed": {"footprint_score": 4, "ground_cover_score": 4, "overall_score": 4, "defect_tags": []}}}}],
        "interior": [{"id": "i1", "meta": {"room_type": "kitchen"}, "cv": interior_cv, "vlm_tier1": {"interior_coherence": {"parsed": {"coherence_score": 4, "realism_score": 4, "defect_tags": []}}}}],
        "coherence": [{"id": "c1", "vlm_tier1": {"building_coherence": {"parsed": {"likely_same_building": True, "same_building_score": 4, "defect_tags": []}}}}],
    }


def test_summarize_and_verify_passes_and_catches_drops(tmp_path: Path) -> None:
    by_mode = _sample_by_mode()
    audits = {"site1": {"buildings_audited": 10, "storey_match_rate": 0.9}}
    summary = eval_run.summarize_and_verify(by_mode, {"ok": True}, audits, tmp_path, vlm_enabled=True)
    assert summary["missing"] == []
    assert (tmp_path / "summary.json").exists()
    assert summary["coherence"]["audit"]["storey_match_weighted"] == 0.9
    assert summary["coherence"]["vlm"]["likely_same_building_rate"] == 1.0

    dropped_cv = _sample_by_mode()
    del dropped_cv["street"][0]["cv_metrics"]["place_pulse"]
    with pytest.raises(RuntimeError, match="street:place_pulse"):
        eval_run.summarize_and_verify(dropped_cv, {"ok": True}, audits, tmp_path, vlm_enabled=True)

    dropped_vlm = _sample_by_mode()
    dropped_vlm["coherence"][0]["vlm_tier1"] = {}
    with pytest.raises(RuntimeError, match="coherence:vlm"):
        eval_run.summarize_and_verify(dropped_vlm, {"ok": True}, audits, tmp_path, vlm_enabled=True)
