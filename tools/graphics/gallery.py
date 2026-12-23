import html
from pathlib import Path


def render(folder: Path, summary):
    base = Path(summary["baseline"])
    best = Path(summary["selected"])
    rows = summary["rounds"]
    board = []
    for r in rows:
        scores = r["scores"] if not r["round"] else r["decision"]["after"]
        live = r["metrics"]["live_ultra"]
        note = "Baseline" if not r["round"] else r["decision"]["reason"]
        verdict = (
            "Selected"
            if r["round"] == summary["best"]
            else "Accepted"
            if r.get("decision", {}).get("accepted")
            else "Earlier"
        )
        board.append(
            f"<tr><td>{r['round']}</td><td>{verdict}</td><td>{live['mean_fps']:.1f}</td><td>{live['p95_ms']:.1f}</td>"
            f"<td>{sum(scores.values()) / len(scores):.1f}</td><td>{html.escape(note)}</td></tr>"
        )
    output = [
        """<!doctype html><html lang="en"><meta charset="utf-8"><title>Graphics review</title>
<style>body{max-width:1500px;margin:auto;background:#11191f;color:#ecf2f2;font:16px system-ui;padding:2rem}
td,th{text-align:left;padding:.6rem;border-bottom:1px solid #44505a}table{border-collapse:collapse;width:100%}
h2,header{color:#88cec2}img,video{width:100%}section,header{display:grid;grid-template-columns:1fr 1fr;gap:1rem}
header{position:sticky;top:0;background:#11191f;padding:1rem 0;font-weight:bold}a{color:inherit}</style>""",
        f"<h1>Hidden Kingdom &nbsp; / &nbsp; {summary['status'].replace('_', ' ')}</h1>",
        "<table><tr><th>Round</th><th>Selection</th><th>Live FPS</th><th>p95 ms</th><th>Mean score</th><th>Critique</th></tr>",
        *board,
        "</table><header><span>Baseline</span><span>Selected round " + str(summary["best"]) + "</span></header>",
        "<section>"
        + "".join(f'<video controls preload="metadata" src="{p.name}/demo.mp4"></video>' for p in (base, best))
        + "</section>",
    ]
    for shot in sorted((base / "shots").glob("*.png")):
        output.append(f"<h2>{html.escape(shot.stem.replace('_', ' '))}</h2><section>")
        for path in (base, best):
            url = f"{path.name}/shots/{shot.name}"
            output.append(f'<a href="{url}"><img loading="lazy" src="{url}" alt="{shot.stem}"></a>')
        output.append("</section>")
    output.append("</html>")
    (folder / "comparison.html").write_text("\n".join(output), encoding="utf-8")
