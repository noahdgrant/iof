"""Temporary: runs scenarios on both builds in turn, and prints what a check-in cost."""
import json, subprocess, sys, time, os
group, temp = sys.argv[1:]
WINDOW, TAIL = 50, 8
psql = lambda sql, db="postgres": subprocess.run(
    ["docker", "exec", "pg", "psql", "-U", "postgres", "-d", db, "-AtF", "\t", "-c", sql],
    check=True, capture_output=True, text=True).stdout.strip()
psql("CREATE EXTENSION pg_stat_statements")
def sample(db):
    cpu = int(open(f"{group}/cpu.stat").readline().split()[1])
    row = psql(f"""SELECT coalesce(sum(calls), 0), coalesce(sum(calls) FILTER (WHERE query LIKE
        'UPDATE devices SET last_check_in%'), 0), coalesce(sum(total_exec_time), 0),
        (SELECT xact_commit FROM pg_stat_database WHERE datname = '{db}')
        FROM pg_stat_statements s JOIN pg_database d ON d.oid = s.dbid WHERE datname = '{db}'""")
    return [time.time(), cpu] + [float(x) for x in row.split("\t")]
runs = [("capacity", "../base/server/iof-load/scenarios/capacity.toml", ["--cpu-quota", "50%"]),
        ("steady", f"{temp}/steady.toml", [])]
out = []
for turn in (1, 2):
    for name, scenario, quota in runs:
        for tree in ("base", "head"):
            db = f"iof_{name}_{tree}_{turn}"
            psql(f"CREATE DATABASE {db}")
            psql("SELECT pg_stat_statements_reset()")
            psql("CHECKPOINT")
            results = f"{temp}/{db}.json"
            args = [f"../{tree}/scripts/load.sh", *quota]
            if quota:
                args += ["--uid", os.environ["USER"] if "USER" in os.environ else "runner"]
            args += ["--plugin", "../base/server/plugins/target/wasm32-wasip2/release/iof_plugin_example.wasm",
                     f"{temp}/{tree}/release", scenario, results, "postgres",
                     f"postgres://postgres:iof@127.0.0.1:5432/{db}", "3"]
            load = subprocess.Popen(args)
            samples = []
            while load.poll() is None:
                samples.append(sample(db))
                time.sleep(1)
            top = psql(f"""SELECT calls, round(total_exec_time::numeric, 0), left(regexp_replace(query, '\\s+', ' ', 'g'), 110)
                FROM pg_stat_statements s JOIN pg_database d ON d.oid = s.dbid
                WHERE datname = '{db}' ORDER BY calls DESC LIMIT 32""")
            end = max(i for i, s in enumerate(samples) if s[0] <= samples[-1][0] - TAIL)
            start = max(i for i, s in enumerate(samples) if s[0] <= samples[end][0] - WINDOW)
            a, b = samples[start], samples[end]
            seconds, cpu, calls, ins, execution, commits = (y - x for x, y in zip(a, b))
            line = (f"{name} {tree} {turn}: exit {load.returncode}, {ins / seconds:.0f} check-ins/s, PostgreSQL CPU "
                    f"{cpu / 1000 / ins:.2f} ms and {calls / ins:.1f} statements and {commits / ins:.2f} commits a "
                    f"check-in, {execution / ins:.2f} ms executing, {cpu / 1e6 / seconds:.2f} CPUs")
            out.append(line)
            print(line, "\n", top, "\n", open(results).read() if os.path.exists(results) else "", flush=True)
            psql(f"DROP DATABASE {db} WITH (FORCE)")
print("\n".join(["", "SUMMARY"] + out))
