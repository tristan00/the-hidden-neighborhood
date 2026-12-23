import json
import re
import subprocess
import wave
from pathlib import Path

LIMIT = 0.6
FFMPEG = r"C:\Users\trist\AppData\Roaming\Python\Python314\site-packages\imageio_ffmpeg\binaries\ffmpeg-win-x86_64-v9.0.2.exe"


def ff(*args, capture=False):
    cmd = [FFMPEG, "-hide_banner", "-y", *[str(a) for a in args]]
    if capture:
        return subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    return subprocess.run(cmd, check=True, capture_output=True)


def frame_entries(frames):
    out = []
    for line in (frames / "timestamps.txt").read_text(encoding="utf-8").splitlines():
        parts = line.split()
        if len(parts) == 2 and (frames / parts[0]).exists():
            out.append(((frames / parts[0]).resolve(), float(parts[1])))
    return out


def capture_stats(entries):
    ts = [t for _, t in entries]
    span = ts[-1] - ts[0]
    gaps = [b - a for a, b in zip(ts, ts[1:])]
    per_s = {}
    for t in ts:
        per_s[int(t - ts[0])] = per_s.get(int(t - ts[0]), 0) + 1
    full = [per_s.get(k, 0) for k in range(int(span))]
    return {"frames": len(ts), "span_s": round(span, 2), "avg_fps": round(len(ts) / max(span, 1e-3), 2),
            "min_fps_1s": min(full) if full else 0, "max_gap_s": round(max(gaps), 3) if gaps else 0,
            "gaps_over_150ms": sum(1 for g in gaps if g > 0.15)}


def encode(frames, audio, out, start_clock=None, end_clock=None, lufs=-16.0):
    entries = frame_entries(frames)
    if start_clock is not None:
        entries = [e for e in entries if e[1] >= start_clock]
    if end_clock is not None:
        entries = [e for e in entries if e[1] <= end_clock]
    if len(entries) < 30:
        raise RuntimeError(f"too few frames: {len(entries)}")
    all_entries = frame_entries(frames)
    work = Path(out).parent
    concat = work / (Path(out).stem + "_concat.txt")
    lines = []
    for i, (fp, t) in enumerate(entries):
        dur = max(0.008, min(0.5, entries[i + 1][1] - t)) if i + 1 < len(entries) else 1 / 30
        lines += [f"file '{str(fp).replace(chr(92), '/')}'", f"duration {dur:.6f}"]
    lines.append(f"file '{str(entries[-1][0]).replace(chr(92), '/')}'")
    concat.write_text("\n".join(lines) + "\n", encoding="utf-8")
    span = entries[-1][1] - entries[0][1]
    args = ["-f", "concat", "-safe", "0", "-i", concat]
    audio = Path(audio)
    has_audio = audio.exists() and audio.stat().st_size > 1000
    if has_audio:
        with wave.open(str(audio), "rb") as wf:
            adur = wf.getnframes() / float(wf.getframerate())
        offset = max(0.0, adur - (all_entries[-1][1] - entries[0][1]))
        norm = f"loudnorm=I={lufs}:TP=-1.5:LRA=11"
        r = ff("-ss", f"{offset:.3f}", "-t", f"{span:.3f}", "-i", audio, "-af", norm + ":print_format=json", "-f", "null", "-", capture=True)
        m = re.search(r"\{[^{}]*\"input_i\"[^{}]*\}", r.stderr)
        if m:
            j = json.loads(m.group(0))
            norm += (f":measured_I={j['input_i']}:measured_TP={j['input_tp']}:measured_LRA={j['input_lra']}"
                     f":measured_thresh={j['input_thresh']}:offset={j['target_offset']}:linear=true")
        args += ["-ss", f"{offset:.3f}", "-i", audio,
                 "-af", norm + f",aresample=48000,alimiter=limit={LIMIT}:attack=4:release=60:level=false", "-c:a", "aac", "-b:a", "192k"]
    args += ["-vf", "fps=30,scale=trunc(iw/2)*2:trunc(ih/2)*2", "-c:v", "libx264", "-preset", "medium", "-crf", "21",
             "-pix_fmt", "yuv420p", "-movflags", "+faststart"]
    if has_audio:
        args += ["-t", f"{span:.3f}"]
    args.append(out)
    ff(*args)
    stats = capture_stats(entries)
    stats["audio"] = has_audio
    return stats


def review(video, outdir, every=1.0, cols=6, scale=320):
    outdir = Path(outdir)
    fr = outdir / "frames"
    fr.mkdir(parents=True, exist_ok=True)
    for p in fr.glob("*.jpg"):
        p.unlink()
    ff("-i", video, "-vf", f"fps=1/{every},scale=640:-2", fr / "s_%04d.jpg")
    shots = sorted(fr.glob("s_*.jpg"))
    per = cols * 5
    sheets = []
    for k in range(0, len(shots), per):
        sheet = outdir / f"sheet_{k // per:02d}.jpg"
        ff("-start_number", k + 1, "-i", fr / "s_%04d.jpg", "-frames:v", 1,
           "-vf", f"scale={scale}:-2,drawtext=text='%{{eif\\:n+{k}\\:d}}s':x=6:y=6:fontsize=20:fontcolor=yellow:box=1:boxcolor=black@0.6,tile={cols}x5",
           sheet)
        sheets.append(str(sheet))
    ff("-i", video, "-lavfi", "showspectrumpic=s=1600x500:legend=1", outdir / "spectrogram.png")
    r = ff("-i", video, "-af", "ebur128=peak=true", "-f", "null", "-", capture=True)
    tail = r.stderr[r.stderr.rfind("Summary:"):] if "Summary:" in r.stderr else r.stderr[-1500:]
    loud = {}
    for key, pat in (("integrated_lufs", r"I:\s+(-?[\d.]+) LUFS"), ("lra_lu", r"LRA:\s+(-?[\d.]+) LU"), ("true_peak_dbfs", r"Peak:\s+(-?[\d.]+) dBFS")):
        m = re.search(pat, tail)
        if m:
            loud[key] = float(m.group(1))
    r = ff("-i", video, "-af", "aresample=48000,asetnsamples=n=48000:p=0,astats=metadata=1:reset=1,ametadata=print:key=lavfi.astats.Overall.RMS_level", "-f", "null", "-", capture=True)
    rms = [float(v) if v not in ("-inf", "inf") else -120.0 for v in re.findall(r"RMS_level=(-?[\d.inf]+)", r.stdout + r.stderr)]
    (outdir / "audio.json").write_text(json.dumps({"loudness": loud, "rms_per_s": [round(v, 1) for v in rms]}), encoding="utf-8")
    return {"sheets": sheets, "loudness": loud, "rms_s": [round(v, 1) for v in rms]}


def frames_at(video, outdir, start, end, fps=4, tag="z"):
    outdir = Path(outdir)
    outdir.mkdir(parents=True, exist_ok=True)
    sheet = outdir / f"{tag}_{start:.1f}_{end:.1f}.jpg"
    n = max(1, int((end - start) * fps))
    cols = min(6, n)
    rows = (n + cols - 1) // cols
    ff("-ss", f"{start:.2f}", "-t", f"{end - start:.2f}", "-i", video, "-frames:v", 1,
       "-vf", f"fps={fps},scale=426:-2,drawtext=text='%{{pts\\:hms\\:{start:.2f}}}':x=4:y=4:fontsize=16:fontcolor=yellow:box=1:boxcolor=black@0.6,tile={cols}x{rows}", sheet)
    return str(sheet)
