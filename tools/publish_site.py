"""Build the hosted site and publish it to the gh-pages branch of PFRecoilSim.

Usage: python tools/publish_site.py            (builds dist/, commits it to gh-pages, pushes)

Only that branch is touched, never main, and never with --force. Commits are always
signed with the GitHub noreply identity below, whatever git is set up with on this
computer, and nothing is pushed if any commit on the branch says otherwise.
"""
import datetime
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REPO = "https://github.com/qrhrqiohj/PFRecoilSim.git"
BRANCH = "gh-pages"
NAME, EMAIL = "Gruber450", "68507886+qrhrqiohj@users.noreply.github.com"
ENV = {**os.environ, "GIT_AUTHOR_NAME": NAME, "GIT_AUTHOR_EMAIL": EMAIL, "GIT_COMMITTER_NAME": NAME,
       "GIT_COMMITTER_EMAIL": EMAIL, "GIT_TERMINAL_PROMPT": "0"}


def git(*args, cwd, check=True):
    r = subprocess.run(["git", "-c", "core.autocrlf=false", *args], cwd=cwd, env=ENV, capture_output=True, text=True)
    if check and r.returncode:
        raise SystemExit(f"git {' '.join(args[:2])} failed:\n{r.stderr.strip()}")
    return r.stdout.strip()


KEEP = 12  # deploys whose files stay up, so a page cached from any of them still works
MANIFEST = "builds.json"


def files_in(d):
    return sorted(p.relative_to(d).as_posix() for p in d.rglob("*") if p.is_file() and ".git" not in p.relative_to(d).parts
                  and p.name != MANIFEST)


def assemble(site):
    """Put dist/ over what's published, keeping the files of the last KEEP deploys."""
    new = files_in(ROOT / "dist")
    m = site / MANIFEST
    old = json.loads(m.read_text(encoding="utf-8")) if m.exists() else ([files_in(site)] if files_in(site) else [])
    builds = ([new] + [b for b in old if b != new])[:KEEP]
    keep = set().union(*builds)
    for f in files_in(site):
        if f not in keep:
            (site / f).unlink()
    shutil.copytree(ROOT / "dist", site, dirs_exist_ok=True)
    # nothing that names this computer's folders (and so its user) goes up: a new file that does
    # stops the publish, an older deploy's file that does is taken down
    bad = [f for f in files_in(site) if private(site / f)]
    if set(bad) & set(new):
        raise SystemExit(f"Not published: {sorted(set(bad) & set(new))} contain this computer's folder or user name.")
    for f in bad:
        (site / f).unlink()
        print("taken down (named this computer's folders):", f)
    builds = [[f for f in b if f not in bad] for b in builds]
    m.write_text(json.dumps(builds, separators=(",", ":")), encoding="utf-8")


def private(p: Path) -> bool:
    data = p.read_bytes().lower()
    return any(s.lower().encode() in data for s in {str(Path.home()), Path.home().as_posix(), Path.home().name, str(ROOT)})


def main():
    # the release date shown at the bottom of the ? help
    init = ROOT / "recoilsim" / "__init__.py"
    init.write_text(re.sub(r'__version__ = ".*?"', f'__version__ = "{datetime.date.today():%Y.%m.%d}"', init.read_text(encoding="utf-8")), encoding="utf-8")
    subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "build_site.py")], check=True)
    work = Path(tempfile.mkdtemp(prefix="recoilsim-site-"))
    try:
        exists = bool(git("ls-remote", "--heads", REPO, BRANCH, cwd=work))
        if exists:
            git("clone", "--quiet", "--single-branch", "--branch", BRANCH, REPO, ".", cwd=work)
        else:
            git("init", "--quiet", "-b", BRANCH, cwd=work)
            git("remote", "add", "origin", REPO, cwd=work)
        assemble(work)
        git("add", "-A", cwd=work)
        if not git("status", "--porcelain", cwd=work):
            print("The site is already up to date.")
            return
        git("commit", "--quiet", "-m", "Update the hosted RecoilSim\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>", cwd=work)
        who = set(git("log", "--format=%an <%ae>%n%cn <%ce>", cwd=work).splitlines())
        if who != {f"{NAME} <{EMAIL}>"}:
            raise SystemExit(f"Not pushed: a commit isn't signed with the noreply identity ({len(who)} identities found).")
        git("push", "--quiet", "origin", f"HEAD:{BRANCH}", cwd=work)
        print("Pushed", git("rev-parse", "--short", "HEAD", cwd=work), "to", BRANCH)
    finally:
        shutil.rmtree(work, ignore_errors=True, onerror=None)


if __name__ == "__main__":
    main()
