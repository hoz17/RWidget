"""Summarize runs from compare.py, using one independent observation per launch."""
import argparse
import csv
from pathlib import Path
from statistics import median

FIELDS = ("ws_mib", "private_mib", "mcycles_s", "updates_s", "per_update",
          "startup_ms", "handles", "audio_active_pct")


def read_samples(path):
    with path.open(encoding="utf-8-sig", newline="") as source:
        for record in csv.DictReader(source):
            if record["app"] not in ("RWidget", "Rainmeter"):
                raise ValueError("Unknown application")
            if record["mode"] not in ("static", "calc33", "calc10", "audio"):
                raise ValueError("Unexpected test case")
            row = {key: (v if key in ("mode", "app") else float(v) if v else None)
                   for key, v in record.items()}
            if row["windows"] != (6 if row["mode"] == "static" else 7):
                raise ValueError("Wrong widget count")
            if row["mode"].startswith("calc") and not row["updates_s"]:
                raise ValueError("Missing update rate. Increase the test duration.")
            row["per_update"] = (row["mcycles_s"] / row["updates_s"]
                                 if row["updates_s"] else None)
            yield row


def summarize(rows):
    if not rows:
        raise ValueError("No observations")
    for mode in sorted({r["mode"] for r in rows}):
        subset = [r for r in rows if r["mode"] == mode]
        rounds = {r["round"] for r in subset}
        for app in ("RWidget", "Rainmeter"):
            group = [r for r in subset if r["app"] == app]
            if sorted(r["round"] for r in group) != sorted(rounds):
                raise ValueError(f"Incomplete or duplicate observations for {app} / {mode}")
            summary = dict(mode=mode, app=app, runs=len(group))
            for field in FIELDS:
                values = [r[field] for r in group if r[field] is not None]
                summary[field] = round(median(values), 4) if values else None
                if field in ("mcycles_s", "updates_s", "ws_mib", "startup_ms"):
                    summary[field + "_min"] = min(values, default=None)
                    summary[field + "_max"] = max(values, default=None)
            yield summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="Run directory containing samples.csv")
    args = parser.parse_args()
    rows = list(read_samples(args.directory / "samples.csv"))
    summaries = list(summarize(rows))
    with (args.directory / "summary.csv").open("w", newline="", encoding="utf-8") as out:
        writer = csv.DictWriter(out, fieldnames=list(summaries[0]))
        writer.writeheader()
        writer.writerows(summaries)
    print(f"{'Mode':<9}{'App':<12}{'Mcycles/s':>12}{'WS (MiB)':>12}{'Updates/s':>12}{'Start (ms)':>12}")
    for s in summaries:
        hz = f"{s['updates_s']:.2f}" if s["updates_s"] else "-"
        print(f"{s['mode']:<9}{s['app']:<12}{s['mcycles_s']:>12.2f}{s['ws_mib']:>12.2f}"
              f"{hz:>12}{s['startup_ms']:>12.2f}")


if __name__ == "__main__":
    main()
