"""Output normalization only; all retrieval is performed by the actual binaries."""
import pathlib


def aise_ids(obj):
    if isinstance(obj, dict):
        obj = obj.get('sessions', obj.get('results', []))
    return [r.get('provider_session_id', r.get('session_id', r.get('id', '').split(':', 1)[-1])) for r in obj]


def webfold_ids(out):
    return list(dict.fromkeys(pathlib.Path(line.split('\t')[0].rsplit(':', 1)[0]).stem
        for line in out.splitlines() if '\t' in line))


def metrics(ids, gold):
    ranks = [i+1 for i, sid in enumerate(ids) if sid in gold]
    rank = min(ranks, default=0)
    return {'hit1': int(rank == 1), 'hit5': int(0 < rank <= 5), 'rr': 1/rank if rank else 0}
