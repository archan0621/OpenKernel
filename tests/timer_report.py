"""Offline analysis. Resampling unit: one whole paired guest boot."""
import json
import math
import random
from pathlib import Path
from statistics import median, mean, geometric_mean


def pct(values, p):
    return sorted(values)[math.ceil(len(values)*p)-1]


def interval(values):
    rng = random.Random(73100)
    sample = sorted(median(rng.choices(values, k=10)) for _ in range(10000))
    return [sample[249], sample[9749]]


def block(data):
    cells = {}
    unit = 1e9/data["hz"]
    for pos, c in enumerate(data["cells"]):
        key = c["cell"]
        if key in cells:
            key = 9
        replay = c["replay"]
        single, periodic = c["live"]
        def cost(x):
            return unit*(x["time"]+x.get("handler", 0))/x["n"]
        families = [cost(single)]
        for kinds in ((0,1), (2,), (3,)):
            families.append(mean(cost(x) for x in replay if x["kind"] in kinds))
        families.append(cost(periodic))
        all_jobs = replay + c["live"]
        late = [dispatch-target for target, _, dispatch in single["samples"]]
        phase = [dispatch-target for target, _, dispatch in periodic["samples"]]
        cells[key] = dict(pos=pos, cost=families, off=max(x["off"] for x in all_jobs)*unit,
                          entry=[entry-target for target,entry,_ in single["samples"]],
                          logical=sum(x["n"] for x in c["live"]),
                          late=late, phase=phase, drift=phase[-1]-phase[0],
                          p99=pct(late,.99), sparse=c["sparse"], checkpoints=c["checkpoints"],
                          **{k:sum(x[k] for x in all_jobs) for k in ("programs","writes","reads","irq")},
                          early=sum(x["early"] for x in c["live"]))
    return cells


def analyze(folder, arch, campaign):
    base = 73100+100*campaign
    def read(seed, variant):
        return json.loads((folder/f"{arch}-{seed}-{variant}"/"128.json").read_text())
    raw = [read(base+i,"lean") for i in range(10)]
    blocks = list(map(block, raw))
    stats = block(read(base,"stats"))
    resolution = median(d["read256"]*1e9/d["hz"]/256 for d in raw)
    rows = []
    for i in range(10):
        gains = [100*(1-geometric_mean(a/b for a,b in zip(x[i]["cost"],x[4]["cost"]))) for x in blocks]
        late = [v for x in blocks for v in x[i]["late"]]
        entries = [v for x in blocks for v in x[i]["entry"]]
        row = dict(cell=i, gains=gains, gain=median(gains), ci=interval(gains),
                   irq_entry_ns=[median(entries),pct(entries,.95),pct(entries,.99),max(entries)],
                   logical=sum(x[i]["logical"] for x in blocks),
                   backend_ns=median(d["backend128"]*1e9/d["hz"]/128 for d in raw),
                   order_half_gain=[median([g for g,b in zip(gains,blocks) if (b[i]["pos"]<5)==first] or [0])
                                    for first in (True,False)],
                   wins=sum(g>0 for g in gains), resolution=resolution,
                   families=[median(x[i]["cost"][j] for x in blocks) for j in range(5)],
                   count=len(late), latency=[median(late),pct(late,.95),pct(late,.99),max(late)],
                   worst_off=max(x[i]["off"] for x in blocks),
                   irq=sum(x[i]["irq"] for x in blocks), sparse=sum(x[i]["sparse"] for x in blocks),
                   retries=sum(x[i]["early"] for x in blocks),
                   checkpoints=sum(x[i]["checkpoints"] for x in blocks),
                   order=[x[i]["pos"] for x in blocks],
                   **{key:median(x[i][key] for x in blocks) for key in ("off","drift","p99")},
                   **{key:stats[i][key] for key in ("reads","writes","programs")})
        rows.append(row)
    noise = median(map(abs,rows[9]["gains"]))
    for i,r in enumerate(rows):
        r["noise"] = noise
        r["primary"] = r["gain"]>=5 and r["gain"]>noise and r["ci"][0]>0 and r["wins"]>=8
        r["risk"] = []
        for key in ("p99","off"):
            jitter = median(abs(x[4][key]-x[9][key]) for x in blocks)
            if r[key]-rows[4][key] > rows[4][key]*.05+max(jitter,resolution):
                r["risk"].append(key)
    return rows


def report(root):
    base = Path((root/"latest").read_text())
    result = {}
    lines = ["# Timer matrix", "", "Guest ns; paired median reduction vs B1. "
             "Reads/programs/register writes from one diagnostic boot per campaign. "
             "Latency across 1000 short dispatches. IRQ-off is a timed transaction proxy.", ""]
    for arch in ("x86","arm64"):
        runs = [analyze(base/str(k),arch,k) for k in range(2)]
        eligible = [i for i,r in enumerate(runs[0][:9]) if r["primary"] and not r["risk"]]
        candidate = max(eligible, key=lambda i:runs[0][i]["gain"],default=4)
        # Same IRQ sensitivity: measured standalone PC text + rodata bytes.
        sizes = {2: 58082, 5: 58050} if arch=="x86" else {}
        tied = [i for i in eligible if runs[0][candidate]["gain"]-runs[0][i]["gain"] <= runs[0][4]["noise"]]
        if tied and all(i in sizes for i in tied):
            candidate = min(tied, key=sizes.get)
        second = runs[1][candidate]
        result[arch] = dict(runs=runs, nominee=candidate,
                            timing_only=candidate if second["primary"] and not second["risk"] else 4)
        for k,rows in enumerate(runs):
            lines += [f"## {arch} campaign {k+1}", "",
                      f"Backend relative write {rows[0]['backend_ns']:.1f} ns. "
                      "Single includes four mutations and dispatch. Latency is per expiry.", "",
                      f"B1 noise {rows[0]['noise']:.2f}%, read {rows[0]['resolution']:.1f} ns.", "",
                      "cell|gain % [95%]|wins|single/ordered/mixed/burst/period|p50/p95/p99/max|off max|reads/programs/writes|IRQ/sparse/retry|phase drift|risk",
                      "|".join(["---"]*10)]
            for i,r in enumerate(rows):
                label = "ABC"[i//3]+str(i%3) if i<9 else "B1 repeat"
                costs="/".join(f"{x:.1f}" for x in r["families"])
                latency="/".join(str(x) for x in r["latency"])
                lines.append(f"{label}|{r['gain']:.2f} [{r['ci'][0]:.2f},{r['ci'][1]:.2f}]|"
                             f"{r['wins']}|{costs}|{latency}|{r['worst_off']:.0f}|"
                             f"{r['reads']}/{r['programs']}/{r['writes']}|"
                             f"{r['irq']}/{r['sparse']}/{r['retries']}|{r['drift']}|{r['risk']}")
            lines.append("")
    for folder in (root,base):
        (folder/"summary.md").write_text("\n".join(lines))
        (folder/"results.json").write_text(json.dumps(result,indent=2))
    print(root/"summary.md")
