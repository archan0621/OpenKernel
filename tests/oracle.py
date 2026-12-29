"""Drive the actual no_std algorithms with independent big integer answers."""
import random
import subprocess

N = 10**9
SEED = 0xC10C


def verify(binary, hz, bits):
    rng = random.Random(SEED)
    limit = min(2**(bits-1)-1, (2**64-1)*hz//N)
    end = limit*N//hz
    fixed = [0, 0, 1, 2, 7, 8, 9, limit-1, limit]
    fixed += [2**i+j for i in range(64) for j in (-1, 0, 1) if 2**i+j <= limit]
    fixed += [hz*s for s in (1, 3600, 86400, 2592000, 31536000) if hz*s <= limit]
    samples = sorted(fixed + [rng.randrange(limit+1) for _ in range(100_000)])
    rows = []
    for i, sample in enumerate(samples):
        start = rng.randrange(limit+1)
        ns = rng.randrange(end+1)
        if i < len(fixed):
            start, ns = 0, fixed[i]*N//hz
        elif i % 3 == 0:
            ns = rng.randrange((limit-start)*N//hz+1)
        elif i % 5 == 0:
            ns = 1
        first = (ns*hz+N-1)//N
        rows.append(f"{sample} {sample*N//hz} {start} {ns} {first} {start+first}")
    rows.append(f"{limit} {end} 0 {end+1} {limit+1} {limit+1}")
    factor = N//hz if N % hz == 0 else 0
    result = subprocess.run([binary, str(hz), str(bits), str(SEED), str(factor)],
                            input="\n".join(rows), text=True, stdout=subprocess.PIPE,
                            check=True, timeout=60)
    error, corrections = map(int, result.stdout.split())
    return dict(hz=hz, bits=bits, cases=len(rows), seed=SEED, factor=factor, max_approx_ns=error,
                corrections=corrections, backwards=0, early=0, mismatch=0,
                drift_ns={ppm: ((hz * 86400 * (1_000_000 + ppm)) // 1_000_000)*N//hz - 86400*N
                          for ppm in (-20, 20)})
