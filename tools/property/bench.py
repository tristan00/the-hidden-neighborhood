"""Which local open-weight vision model finds yard objects? Each model scores every gold chip per class (the chip's
presence score: the best detection's confidence, or an image-text similarity), and is compared with the gold
labels (gold.py): AUC and best F1 per class, positives = clearly present, negatives = not marked present or unsure.

  python tools/property/bench.py run --model owlv2      scores -> DATA/gold/scores_<model>.json
  python tools/property/bench.py table                  every model's AUC / F1 per class
  python tools/property/bench.py top --model M --cls C  the chips a model rates highest for a class (for spot checks)

Models: owlv2 (google/owlv2-base-patch16-ensemble), owlv2l (large), gdino (IDEA-Research/grounding-dino-base),
siglip2 (google/siglip2-so400m-patch14-384, zero-shot), remoteclip (RemoteCLIP ViT-L/14, zero-shot), qwenvl (Qwen2.5-VL-7B,
asked which objects it sees).
"""

import argparse
import json
import sys
import time
import warnings
from pathlib import Path

import numpy as np
import torch
from PIL import Image

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA  # noqa: E402
from gold import CLASSES, GOLD  # noqa: E402

DEV = "cuda"
NAMES = {  # what each class is called in a text prompt
    "pool": "swimming pool", "trampoline": "trampoline", "play_set": "playground swing set", "shed": "garden shed",
    "greenhouse": "greenhouse", "deck": "wooden deck", "patio": "paved patio", "raised_bed": "raised garden bed",
    "hot_tub": "hot tub", "car": "car",
}


def chips(ids=None):
    lab = json.load(open(GOLD / "labels.json"))
    ids = ids or sorted(json.load(open(GOLD / "index.json")))
    for cid in ids:
        z = np.load(GOLD / "chips" / f"{cid}.npz")
        yield cid, Image.fromarray(z["rgb"]), lab.get(cid)


# ---------------------------------------------------------------------------------------------------- models
def run_owl(name):
    from transformers import Owlv2ForObjectDetection, Owlv2Processor

    proc = Owlv2Processor.from_pretrained(name)
    model = Owlv2ForObjectDetection.from_pretrained(name, torch_dtype=torch.float16).to(DEV).eval()
    texts = [[f"a {NAMES[c]}" for c in CLASSES]]
    out = {}
    for cid, im, _ in chips():
        inp = proc(text=texts, images=im, return_tensors="pt").to(DEV)
        inp["pixel_values"] = inp["pixel_values"].half()
        with torch.no_grad():
            o = model(**inp)
        logits = o.logits[0].float().sigmoid()  # (boxes, classes)
        out[cid] = {c: float(logits[:, i].max()) for i, c in enumerate(CLASSES)}
    return out


def run_gdino(name="IDEA-Research/grounding-dino-base"):
    from transformers import AutoModelForZeroShotObjectDetection, AutoProcessor

    proc = AutoProcessor.from_pretrained(name)
    model = AutoModelForZeroShotObjectDetection.from_pretrained(name).to(DEV).eval()
    out = {}
    for cid, im, _ in chips():
        scores = {}
        for c in CLASSES:  # one prompt per class: grounding DINO's joint prompts let classes steal each other's boxes
            inp = proc(images=im, text=f"{NAMES[c]}.", return_tensors="pt").to(DEV)
            with torch.no_grad():
                o = model(**inp)
            scores[c] = float(o.logits[0].sigmoid().max())
        out[cid] = scores
    return out


def run_siglip(name="google/siglip2-so400m-patch14-384"):
    from transformers import AutoModel, AutoProcessor

    proc = AutoProcessor.from_pretrained(name)
    model = AutoModel.from_pretrained(name, torch_dtype=torch.float16).to(DEV).eval()
    texts = [f"an aerial photo of a backyard with a {NAMES[c]}" for c in CLASSES]
    out = {}
    for cid, im, _ in chips():
        inp = proc(text=texts, images=im, return_tensors="pt", padding="max_length").to(DEV)
        inp["pixel_values"] = inp["pixel_values"].half()
        with torch.no_grad():
            o = model(**inp)
        s = o.logits_per_image[0].float().sigmoid()
        out[cid] = {c: float(s[i]) for i, c in enumerate(CLASSES)}
    return out


def run_remoteclip():
    import open_clip
    from huggingface_hub import hf_hub_download

    ckpt = hf_hub_download("chendelong/RemoteCLIP", "RemoteCLIP-ViT-L-14.pt")
    model, _, pre = open_clip.create_model_and_transforms("ViT-L-14")
    model.load_state_dict(torch.load(ckpt, map_location="cpu"))
    model = model.to(DEV).eval()
    tok = open_clip.get_tokenizer("ViT-L-14")
    texts = tok([f"an aerial photo of a backyard with a {NAMES[c]}" for c in CLASSES] + ["an aerial photo of a backyard"]).to(DEV)
    with torch.no_grad():
        tf = model.encode_text(texts)
        tf = tf / tf.norm(dim=-1, keepdim=True)
    out = {}
    for cid, im, _ in chips():
        with torch.no_grad():
            f = model.encode_image(pre(im)[None].to(DEV))
            f = f / f.norm(dim=-1, keepdim=True)
        sim = (f @ tf.T)[0].float()
        base = sim[-1]
        out[cid] = {c: float(sim[i] - base) for i, c in enumerate(CLASSES)}
    return out


def run_qwen(name="Qwen/Qwen2.5-VL-7B-Instruct"):
    from transformers import AutoModelForImageTextToText, AutoProcessor

    proc = AutoProcessor.from_pretrained(name)
    model = AutoModelForImageTextToText.from_pretrained(name, torch_dtype=torch.bfloat16).to(DEV).eval()
    q = ("This is an aerial photo (32 m across) of a residential yard. For each of these objects answer yes or no: is it "
         "visible in the photo? " + ", ".join(NAMES[c] for c in CLASSES) + ". Answer as JSON {\"object\": \"yes\"|\"no\"}.")
    out = {}
    yes_ids = proc.tokenizer.encode(" yes", add_special_tokens=False) + proc.tokenizer.encode("yes", add_special_tokens=False)
    for cid, im, _ in chips():
        msgs = [{"role": "user", "content": [{"type": "image"}, {"type": "text", "text": q}]}]
        prompt = proc.apply_chat_template(msgs, add_generation_prompt=True)
        inp = proc(text=[prompt], images=[im.resize((640, 640))], return_tensors="pt").to(DEV)
        with torch.no_grad():
            g = model.generate(**inp, max_new_tokens=160, do_sample=False)
        txt = proc.batch_decode(g[:, inp["input_ids"].shape[1]:], skip_special_tokens=True)[0]
        s = {}
        low = txt.lower()
        for c in CLASSES:
            k = low.find(NAMES[c])
            s[c] = 1.0 if k >= 0 and "yes" in low[k:k + len(NAMES[c]) + 12] else 0.0
        out[cid] = s
    return out


RUN = {
    "owlv2": lambda: run_owl("google/owlv2-base-patch16-ensemble"),
    "owlv2l": lambda: run_owl("google/owlv2-large-patch14-ensemble"),
    "gdino": run_gdino,
    "siglip2": run_siglip,
    "remoteclip": run_remoteclip,
    "qwenvl": run_qwen,
}


# ---------------------------------------------------------------------------------------------------- scoring
def auc(pos, neg):
    if not pos or not neg:
        return None
    pos, neg = np.array(pos), np.array(neg)
    return float(((pos[:, None] > neg[None]).sum() + 0.5 * (pos[:, None] == neg[None]).sum()) / (len(pos) * len(neg)))


def best_f1(pos, neg):
    if not pos:
        return None
    best = 0.0
    for t in sorted(set(pos) | set(neg)):
        tp = sum(p >= t for p in pos)
        fp = sum(n >= t for n in neg)
        fn = len(pos) - tp
        best = max(best, 2 * tp / max(1, 2 * tp + fp + fn))
    return best


def table():
    lab = json.load(open(GOLD / "labels.json"))
    rows = []
    for f in sorted(GOLD.glob("scores_*.json")):
        m = f.stem[7:]
        sc = json.load(open(f))
        meta = sc.pop("_meta", {})
        r = {"model": m, "s": meta.get("s")}
        for c in CLASSES:
            pos = [sc[k][c] for k, v in lab.items() if k in sc and c in v["yes"]]
            neg = [sc[k][c] for k, v in lab.items() if k in sc and c not in v["yes"] and c not in v["unsure"]]
            a, f1 = auc(pos, neg), best_f1(pos, neg)
            r[c] = f"{a:.2f}/{f1:.2f}" if a is not None else "-"
        rows.append(r)
    cls = [c for c in CLASSES if any(r[c] != "-" for r in rows)]
    print("| model | s | " + " | ".join(cls) + " |")
    print("|---|---|" + "---|" * len(cls))
    for r in rows:
        print(f"| {r['model']} | {r['s']} | " + " | ".join(r[c] for c in cls) + " |")
    print("\nAUC / best F1 per class; positives:", {c: sum(c in v["yes"] for v in lab.values()) for c in cls})


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["run", "table", "top"])
    ap.add_argument("--model")
    ap.add_argument("--cls")
    a = ap.parse_args()
    if a.step == "run":
        t0 = time.time()
        sc = RUN[a.model]()
        sc["_meta"] = {"s": round(time.time() - t0)}
        json.dump(sc, open(GOLD / f"scores_{a.model}.json", "w"))
        table()
    elif a.step == "table":
        table()
