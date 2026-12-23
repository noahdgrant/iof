"""Temporary: runs scenarios on three builds in turn, and prints what a check-in cost."""
import json, subprocess, sys, time, os
group, temp = sys.argv[1:]
WINDOW, TAIL = 40, 8
psql = lambda sql, db="postgres": subprocess.run(
    ["docker", "exec", "pg", "psql", "-U", "postgres", "-d", db, "-AtF", "\t", "-c", sql],
    check=True, capture_output=True, text=True).stdout.strip()
psql("CREATE EXTENSION pg_stat_statements")
# What each check-in reads of its device: once each, but on the branch a check-in that changed
# something reads it twice, which its transaction, counted by the turn it takes, tells.
DEVICE = """(query LIKE 'SELECT d.first_check_in, d.last_check_in, d.firmware_version%' OR
    query LIKE 'SELECT p.settings_version, d.report_digest%')"""
APPLY = "query LIKE 'SELECT report_sequence, held_set, report_take%'"
def sample(db):
    cpu = int(open(f"{group}/cpu.stat").readline().split()[1])
    row = psql(f"""SELECT coalesce(sum(calls), 0), coalesce(sum(calls) FILTER (WHERE {DEVICE}), 0),
        coalesce(sum(calls) FILTER (WHERE {APPLY}), 0), coalesce(sum(total_exec_time), 0),
        (SELECT xact_commit FROM pg_stat_database WHERE datname = '{db}')
        FROM pg_stat_statements s JOIN pg_database d ON d.oid = s.dbid WHERE datname = '{db}'""")
    return [time.time(), cpu] + [float(x) for x in row.split("\t")]
runs = [("steady", []), ("capacity", ["--cpu-quota", "50%"])]
out = []
for turn in (1, 2):
    for name, quota in runs:
        for tree in ("before", "base", "head"):
            db = f"iof_{name}_{tree}_{turn}"
            psql(f"CREATE DATABASE {db}")
            psql("SELECT pg_stat_statements_reset()")
            psql("CHECKPOINT")
            results = f"{temp}/{db}.json"
            args = [f"../{tree}/scripts/load.sh", *quota]
            if quota:
                args += ["--uid", os.environ.get("USER", "runner")]
            args += ["--plugin", "../base/server/plugins/target/wasm32-wasip2/release/iof_plugin_example.wasm",
                     f"{temp}/{tree}/release", f"{temp}/{name}.toml", results, "postgres",
                     f"postgres://postgres:iof@127.0.0.1:5432/{db}", "3"]
            load = subprocess.Popen(args)
            samples = []
            while load.poll() is None:
                samples.append(sample(db))
                time.sleep(1)
            top = psql(f"""SELECT calls, round(total_exec_time::numeric, 0), left(regexp_replace(query, '\\s+', ' ', 'g'), 110)
                FROM pg_stat_statements s JOIN pg_database d ON d.oid = s.dbid
                WHERE datname = '{db}' ORDER BY calls DESC LIMIT 24""")
            end = max(i for i, s in enumerate(samples) if s[0] <= samples[-1][0] - TAIL)
            start = max(i for i, s in enumerate(samples) if s[0] <= samples[end][0] - WINDOW)
            a, b = samples[start], samples[end]
            seconds, cpu, calls, read, applied, execution, commits = (y - x for x, y in zip(a, b))
            # On the branch every check-in that is applied read its device before too, once the
            # copy remembers the project.
            ins = read - applied if tree == "head" else read
            answered = json.load(open(results))["check_ins"] if os.path.exists(results) else {}
            line = (f"{name} {tree} {turn}: exit {load.returncode}, {ins / seconds:.0f} check-ins/s "
                    f"({applied / ins:.1%} applied; the harness says {answered.get('per_second')} answered, "
                    f"{answered.get('refused')} refused, {answered.get('failed')} failed), PostgreSQL CPU "
                    f"{cpu / 1000 / ins:.3f} ms and {calls / ins:.2f} statements and {commits / ins:.2f} commits a "
                    f"check-in, {execution / ins:.3f} ms executing, {cpu / 1e6 / seconds:.2f} CPUs")
            out.append(line)
            print(line, "\n", top, "\n", open(results).read() if os.path.exists(results) else "", flush=True)
            psql(f"DROP DATABASE {db} WITH (FORCE)")
# The release's gate on the branch, at twice the offer it has on main.
gate = []
for copies in (1, 3):
    psql(f"CREATE DATABASE gate_{copies}")
    gate.append(f"{temp}/gate-{copies}.json")
    subprocess.run(["../head/scripts/load.sh", "--cpu-quota", "15%", "--uid", os.environ.get("USER", "runner"),
        "--plugin", "../base/server/plugins/target/wasm32-wasip2/release/iof_plugin_example.wasm",
        f"{temp}/head/release", f"{temp}/capacity.toml", gate[-1], "postgres",
        f"postgres://postgres:iof@127.0.0.1:5432/gate_{copies}", str(copies)])
    print(open(gate[-1]).read(), flush=True)
verdict = subprocess.run(["../head/scripts/capacity-gate.py", *gate], capture_output=True, text=True)
out.append(f"gate: exit {verdict.returncode}: {verdict.stdout}{verdict.stderr}")
print("\n".join(["", "SUMMARY"] + out))
