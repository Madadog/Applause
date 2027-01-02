#!/usr/bin/env python3
"""Run the tests, or the part of them that a change can have broken.

    ./test.py               quick: what the changes since `main` touch, without
                            the programs that are known to be slow
    ./test.py --affected    all that the changes since `main` touch
    ./test.py --all         everything, as `cargo test --workspace` does
    ./test.py --failed      what failed last time
    ./test.py sizes piano   the programs with one of these in their names

    --since REF             changes since another commit
    -k WORD                 only the tests with this in their names
    --without NAME          not the programs with this in their names (again for more)
    --pictures              write the pictures of the snapshot tests anew
    --list                  say what would be run, and run nothing

Every file in a crate's `tests/` is a program of its own. They are run several at
a time, the longest first, and those that measure time by themselves at the end.
What each says is in target/tests/NAME.log. How long each took is kept there too:
it is what "slow" goes by, over ten seconds. What is left out is always named.
"""
import argparse
import json
import os
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

ROOT = Path(__file__).resolve().parent
OUT = ROOT / "target" / "tests"
SLOW = 10.0
# Programs that hold the time something takes to a limit.
ALONE = re.compile(r"(speed|realtime|perf|cost|bench)$")


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=ROOT, stdout=subprocess.PIPE, text=True)


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, stdout=subprocess.PIPE, text=True, check=True).stdout


def read(name):
    try:
        return json.loads((OUT / name).read_text())
    except (OSError, ValueError):
        return {}


def changed(since):
    """The files changed since the branch left `since`, uncommitted ones too."""
    base = git("merge-base", since, "HEAD").strip()
    new = git("ls-files", "--others", "--exclude-standard")
    return set((git("diff", "--name-only", base) + new).splitlines())


def touched(files):
    """What `files` can have broken: whole crates, and single programs of others."""
    meta = json.loads(cargo("metadata", "--format-version=1", "--no-deps").stdout)
    crates = {p["name"]: p for p in meta["packages"]}
    at = {n: Path(p["manifest_path"]).parent.relative_to(ROOT) for n, p in crates.items()}
    whole, single = set(), set()
    for f in map(Path, files):
        name = next((n for n, d in at.items() if d in f.parents), None)
        if name is None:
            if f.name in ("Cargo.toml", "Cargo.lock"):
                return set(crates), set()
            continue
        inside = f.relative_to(at[name]).parts
        if inside[0] != "tests":
            whole.add(name)
        elif len(inside) == 2 and f.suffix == ".rs":
            single.add((name, f.stem))
        else:
            # Something its tests share, a picture or a module, maybe another
            # crate's tests too.
            single.add((name, None))
    needs = {n: {d["name"] for d in p["dependencies"]} for n, p in crates.items()}
    while more := {n for n in needs if n not in whole and needs[n] & whole}:
        whole |= more
    # It reads every crate's files.
    whole.add("applause-boundaries")
    return whole, single


def build(names):
    """Build the programs; all features as the whole workspace has them, or cargo
    would build everything a second time for a few of them."""
    # A name can begin with its crate's, as they are written here.
    here = "|".join(d.name for d in (ROOT / "crates").iterdir())
    names = [re.sub(rf"^({here})-", "", n) for n in names]
    picks = [a for n in names for a in ("--test", f"*{n}*")]
    if any(re.fullmatch(here, n) for n in names):
        picks = []
    elif picks:
        picks.append("--lib")
    args = ["test", "--workspace", "--no-run", "--message-format=json-render-diagnostics", *picks]
    with open(OUT / "build.log", "w") as log:
        made = subprocess.run(["cargo", *args], cwd=ROOT, stdout=subprocess.PIPE, stderr=log, text=True)
    if made.returncode:
        said = (OUT / "build.log").read_text()
        said = said[said.find("error"):]
        print(said.split("\nhelp: available")[0], file=sys.stderr)
        sys.exit(made.returncode)
    out = []
    for line in made.stdout.splitlines():
        m = json.loads(line) if line.startswith("{") else {}
        if m.get("executable") and m["profile"]["test"]:
            here = Path(m["manifest_path"]).parent
            crate = "applause-" + here.name
            kind = m["target"]["kind"][0]
            name = m["target"]["name"] if kind == "test" else kind
            out.append({"id": f"{here.name}-{name}", "crate": crate, "name": name,
                        "exe": m["executable"], "cwd": str(here)})
    return out


def run(p, args):
    env = dict(os.environ, CARGO_MANIFEST_DIR=p["cwd"], RUST_BACKTRACE="0")
    # A plugin's window opens without a screen.
    env.setdefault("QT_QPA_PLATFORM", "offscreen")
    if args.pictures:
        env["UPDATE_SNAPSHOTS"] = "1"
    began = time.time()
    with open(OUT / f"{p['id']}.log", "w") as log:
        code = subprocess.run([p["exe"], *([args.k] if args.k else [])], cwd=p["cwd"], env=env,
                              stdout=log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL).returncode
    return p, code, time.time() - began


def why(p):
    """The names of the tests that failed, and the first words of each."""
    said = (OUT / f"{p['id']}.log").read_text(errors="replace")
    for name in re.findall(r"^test (.*) \.\.\. FAILED$", said, re.M):
        print(f"        {name}")
    for picture, by in re.findall(r"'(.*)' Image did not match snapshot. Diff: (\d+)", said):
        print(f"          the picture {picture} is another one by {by} pixels")
    for words in re.findall(r"panicked at (?!.*core/src/ptr)(.*(?:\n.+){0,4})", said)[:5]:
        print("          " + words.replace("\n", "\n          "))


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("names", nargs="*")
    for flag in ("--all", "--affected", "--failed", "--pictures", "--list"):
        ask.add_argument(flag, action="store_true")
    ask.add_argument("--since", default="origin/main")
    ask.add_argument("-k", metavar="WORD")
    ask.add_argument("--without", metavar="NAME", action="append", default=[])
    args = ask.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    began, took = time.time(), read("times.json")

    programs = build(args.names)
    left = []
    if args.names:
        programs = [p for p in programs if any(n in p["id"] for n in args.names)]
    elif args.failed:
        failed = set(read("failed.json") or [])
        programs = [p for p in programs if p["id"] in failed]
    elif not args.all:
        whole, single = touched(changed(args.since))
        programs = [p for p in programs if p["crate"] in whole
                    or (p["crate"], p["name"]) in single or (p["crate"], None) in single]
        if not args.affected:
            slow = lambda p: (took.get(p["id"], 0) > SLOW or ALONE.search(p["name"])) \
                and (p["crate"], p["name"]) not in single
            left = [p for p in programs if slow(p)]
            programs = [p for p in programs if not slow(p)]
    left += [p for p in programs if any(n in p["id"] for n in args.without)]
    programs = [p for p in programs if p not in left]
    programs.sort(key=lambda p: -took.get(p["id"], 5))
    alone = [p for p in programs if ALONE.search(p["name"])]
    together = [p for p in programs if not ALONE.search(p["name"])]
    print(f"{len(programs)} programs, built in {time.time() - began:.0f} s", flush=True)
    if left:
        print("left out: " + " ".join(sorted(p["id"] for p in left)), flush=True)
    if args.list:
        print("\n".join(p["id"] for p in programs))
        return 0

    failed, tests = [], 0

    def done(result):
        nonlocal tests
        p, code, seconds = result
        said = (OUT / f"{p['id']}.log").read_text(errors="replace")
        tests += sum(map(int, re.findall(r"^test result: .*? (\d+) passed", said, re.M)))
        if not args.k:
            took[p["id"]] = round(seconds, 1)
            (OUT / "times.json").write_text(json.dumps(took, indent=0, sort_keys=True))
        if code:
            failed.append(p["id"])
            print(f"FAILED  {p['id']} ({seconds:.0f} s)", flush=True)
            why(p)

    # Each program has a thread for each core already; a few at once keep them
    # busy while one of them waits for its last test.
    with ThreadPoolExecutor(max(1, (os.cpu_count() or 2) * 3 // 4)) as pool:
        for going in as_completed([pool.submit(run, p, args) for p in together]):
            done(going.result())
    for p in alone:
        done(run(p, args))
    if args.all:
        with open(OUT / "doc.log", "w") as log:
            doc = subprocess.run(["cargo", "test", "--workspace", "--doc"], cwd=ROOT, stdout=log, stderr=log)
        if doc.returncode:
            failed.append("doc")
            print("FAILED  the examples in the comments: target/tests/doc.log")
    (OUT / "failed.json").write_text(json.dumps(failed))
    print(f"{tests} tests passed in {len(programs) - len(failed)} programs, {len(failed)} programs failed, "
          f"{time.time() - began:.0f} s")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
