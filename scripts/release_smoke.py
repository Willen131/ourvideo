"""Stage the portable build and exercise it from its final location on Windows."""
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile
import time
import uuid

root = Path(os.environ["OURVIDEO_ROOT"]).resolve()
cache = (root / "_cache").resolve()
logs = root / "_work/logs"
dist = root / "dist/OurVideo-v0.1.0-win64"
stage = Path(sys.argv[1]).resolve()
assert stage.parent == cache and stage.name.startswith("package-")
assert dist.resolve() == dist and dist.is_relative_to(root)
required = {
    "ourvideo.exe", "ourvideo-cli.exe", "ourvideo-mcp.exe",
    "README.md", "launch-ourvideo.bat",
    "ofx/ourvideo_ofx_bridge.dll", "ofx/ov_film_grain.ofx", "ofx/ov_chromatic_aberration.ofx",
    "assets/branding/ourvideo.ico", "assets/branding/ovproj.ico",
    "assets/branding/ourvideo.svg", "assets/branding/ourvideo-256.png",
    "skills/ourvideo-motion-director/SKILL.md", "skills/ourvideo-motion-director/rules.json",
    "baker-pool/package.json", "baker-pool/tsconfig.json", "baker-pool/README.md",
}
required.update(f"baker-pool/src/{p.name}" for p in (root / "packages/baker-pool/src").glob("*.ts"))
files = {p.relative_to(stage).as_posix() for p in stage.rglob("*") if p.is_file()}
assert files == required, files ^ required
assert all((stage / p).stat().st_size for p in required)
dist.parent.mkdir(exist_ok=True)
if dist.exists():
    dist.rename(cache / f"previous-release-{uuid.uuid4()}")
stage.rename(dist)
os.chdir(dist)

# A fresh app cache keeps development plugins and autosaves out of the smoke test.
scratch = Path(tempfile.mkdtemp(prefix="release-smoke-", dir=cache))
os.environ.update(
    OURVIDEO_ROOT=str(dist),
    OURVIDEO_CACHE_DIR=str(scratch),
    OURVIDEO_TOKEN_DIR=str(scratch / "control"),
    OURVIDEO_OFX_PATH=str(dist / "ofx"),
    OURVIDEO_MEDIA_ROOTS=os.pathsep.join(map(str, [cache, logs, dist])),
    OURVIDEO_BAKER_PORT="47597",
)
gui = dist / "ourvideo.exe"
cli = dist / "ourvideo-cli.exe"
project = logs / "stage5-showcase.ovproj"
shot = logs / "stage5-release-gui.png"
video = logs / "stage5-release-final.mp4"
sheet = logs / "stage5-release-sheet.png"
for output in (shot, video, sheet):
    output.unlink(missing_ok=True)


def run(*args):
    return subprocess.check_output(args, timeout=120, text=True, encoding="utf-8")


def dimensions(path):
    data = path.read_bytes()
    assert data.startswith(b"\x89PNG\r\n\x1a\n") and data.endswith(b"IEND\xaeB\x60\x82")
    return struct.unpack_from(">II", data, 16)


def completed_png():
    try:
        with shot.open("rb") as f:
            f.seek(-8, os.SEEK_END)
            return f.read() == b"IEND\xaeB\x60\x82"
    except OSError:
        return False


start = time.perf_counter_ns()
with subprocess.Popen([gui, "--control-port", "47595", "--snapshot-png", shot]) as process:
    while not completed_png():
        if process.poll() is not None and not completed_png():
            raise RuntimeError(f"GUI exited before screenshot with {process.returncode}")
        if time.perf_counter_ns() - start > 60_000_000_000:
            process.terminate()
            raise TimeoutError("desktop screenshot")
        time.sleep(0.001)
    elapsed_ns = time.perf_counter_ns() - start
    try:
        result = process.wait(timeout=15)
    except subprocess.TimeoutExpired:
        process.terminate()
        raise
    if result != 0:
        raise RuntimeError("desktop returned a nonzero exit code")
size = dimensions(shot)
assert size[0] >= 800 and size[1] >= 500
print("Launch to first complete screenshot (ms)", elapsed_ns / 1e6, size, flush=True)
pe = run(sys.executable, "-B", root / "apps/ourvideo-desktop/verify_pe.py", gui)
print(pe, flush=True)
assert all(f"RT_GROUP_ICON {group} " in pe for group in [101, 102])
assert "ProductName=OurVideo" in pe
assert "ourvideo-mcp" in run(dist / "ourvideo-mcp.exe", "--help")

print(run(cli, "render", "--project", project, "--out", video, "--end", "120"))
frames = [0, 15, 30, 45, 60, 75, 90, 105, 119]
preview = json.loads(run(cli, "preview", "--project", project, "--out", sheet,
                         "--frames", ",".join(map(str, frames)), "--cell-size", "480"))
assert preview["frames"] == frames and preview["cols"] == preview["rows"] == 3
assert dimensions(sheet) == (1440, 810)
probe = json.loads(run("ffprobe", "-v", "error", "-select_streams", "v:0",
                       "-show_entries", "stream=codec_name,width,height,nb_frames,r_frame_rate,duration,pix_fmt",
                       "-of", "json", video))
print(probe)
stream, = probe["streams"]
assert stream["codec_name"] == "h264" and stream["nb_frames"] == "120"
assert (stream["width"], stream["height"], stream["r_frame_rate"]) == (1920, 1080, "60/1")
run("ffmpeg", "-v", "error", "-xerror", "-i", video, "-f", "null", "-")
run("ffmpeg", "-v", "error", "-xerror", "-i", shot, "-f", "null", "-")

# Exclude closed TCP connections retained by Windows in TIME_WAIT.
run("powershell.exe", "-NoProfile", "-Command", r"""
$ErrorActionPreference = 'Stop'
$ports = 47580,47581,47582,47583,47585,47586,47587,47588,47590,47595
$live = Get-NetTCPConnection | Where-Object {
    ($_.LocalPort -in $ports -or $_.RemotePort -in $ports) -and
    $_.State -notin 'TimeWait','Closed','Bound'
}
if ($live) { throw "Stage 5 sockets still active: $($live.LocalPort)" }
$edge = Get-CimInstance Win32_Process -Filter "Name='msedge.exe'" | Where-Object {
    $_.CommandLine -match '[/\\]baker[/\\]475(80|82|85|87)[/\\]browser-'
}
if ($edge) { throw "Baker profile in use: $($edge.ProcessId)" }
""")


def read(name):
    return (logs / f"stage5-{name}").read_text(encoding="utf-8", errors="replace")


def rust_tests(name):
    log = read(name)
    assert not re.search(r"^warning[:\[]", log, re.M)
    rows = re.findall(r"test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored", log)
    assert rows and "test result: FAILED" not in log
    passed, failed, ignored = [sum(map(int, col)) for col in zip(*rows)]
    assert passed and not failed and not ignored
    return dict(passed=passed, failed=failed, ignored=ignored)


def stress_record(name):
    prefix = f"stage5-{name}.json "
    line, = [line for line in read("stress.log").splitlines() if line.startswith(prefix)]
    return json.loads(line[len(prefix):])


node = read("baker-tests.log")
totals = {k: int(v) for k, v in re.findall(r"\b(tests|pass|fail|cancelled|skipped|todo) (\d+)\s*$", node, re.M)}
assert totals["tests"] == totals["pass"] > 0 and totals["fail"] == 0
metrics = {
    "tests": {"workspace": rust_tests("release-tests.log"),
              "standaloneStress": rust_tests("stress.log"), "baker": totals},
    "render": stress_record("render"),
    "chaos": stress_record("chaos"),
    "workspaceRender": json.loads(read("render.json")),
    "acceptance": {
        "packageFiles": len(files),
        "launchToCompletePngMs": elapsed_ns / 1e6, "screenshotPixels": size,
        "coldStart": "new process, empty app cache, first PNG IEND observed with 1 ms polling",
        "pe": pe.splitlines(), "video": stream, "auditFrames": frames,
        "activeTestSockets": 0, "lingeringBakerEdge": 0,
    },
    "artifacts": [p.as_posix() for p in [dist, shot, video, sheet, project,
                  logs / "stage5-stress-export.mp4", logs / "stage5-stress-sheet.png"]],
}
(logs / "stage5-metrics.json").write_text(json.dumps(metrics, indent=2) + "\n", encoding="utf-8")
