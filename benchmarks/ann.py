"""Compare USearch HNSW against exhaustive top-12 on generated stills only."""
import argparse
from importlib.metadata import version
import json
from pathlib import Path
import sqlite3
from time import perf_counter

import numpy as np
from usearch.index import Index


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("--queries", type=int, default=100)
    parser.add_argument("--threads", type=int, default=4)
    args = parser.parse_args()
    meta = json.loads((args.run / "generate.json").read_text(encoding="utf-8"))
    n = meta["vectors"]
    if (meta["mode"] != "synthetic" or n != meta["assets"] or n < 12
            or args.queries < 1 or args.threads < 1):
        parser.error("use a generated catalog with one vector per still and at least 12 rows")
    db = sqlite3.connect((args.run / "synthetic.db").resolve().as_uri() + "?mode=ro", uri=True)
    vectors = np.empty((n, meta["dimensions"]), dtype=np.float32)
    rows = db.execute("SELECT asset_id, vector FROM visual_vectors WHERE model=? ORDER BY asset_id", (meta["model"],))
    index = 0
    for index, (asset, blob) in enumerate(rows, start=1):
        if asset != index:
            raise ValueError("expected contiguous still IDs")
        vectors[index - 1] = np.frombuffer(blob, dtype="<f4")
    db.close()
    if index != n:
        raise ValueError("missing vectors")
    rng = np.random.default_rng(71)
    queries = rng.standard_normal((args.queries, vectors.shape[1]), dtype=np.float32)
    queries /= np.linalg.norm(queries, axis=1, keepdims=True)
    # Independent probes avoid trivial self-matches. Generation and I/O are untimed.
    truth = [set(np.argpartition(vectors @ q, -12)[-12:]) for q in queries]
    graph = Index(ndim=vectors.shape[1], metric="cos", dtype="f32", connectivity=16,
                  expansion_add=128)
    start = perf_counter()
    graph.add(np.arange(n, dtype=np.uint64), vectors, threads=args.threads)
    report = dict(usearch=version("usearch"), vectors=n, queries=args.queries,
                  build_seconds=perf_counter() - start, threads=args.threads,
                  graph_bytes=graph.serialized_length, results=[])
    for ef in (64, 256, 1024):
        graph.expansion_search = ef
        graph.search(queries[0], count=12)
        times, recall = [], []
        for query, expected in zip(queries, truth):
            start = perf_counter()
            found = graph.search(query, count=12)
            times.append(1000 * (perf_counter() - start))
            recall.append(len(expected.intersection(found.keys)) / 12)
        report["results"].append(dict(ef=ef, recall_at_12=float(np.mean(recall)),
                                      p50_ms=float(np.median(times)), p95_ms=float(np.percentile(times, 95))))
    print(json.dumps(report))


if __name__ == "__main__":
    main()
