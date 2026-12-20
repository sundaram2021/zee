"""Launch the actual native application with a disposable local project."""
from pathlib import Path
import os
import subprocess
import tempfile
import time

with tempfile.TemporaryDirectory() as temp:
    repo = Path(temp) / "Zee fixture"
    data = Path(temp) / "Zee state"
    subprocess.run(["git", "init", "-q", "-b", "main", str(repo)], check=True)
    subprocess.run(["git", "-C", str(repo), "-c", "user.name=Test",
                    "-c", "user.email=test@example.invalid",
                    "commit", "--allow-empty", "-qm", "initial"], check=True)
    binary = Path("target/release") / ("zee.exe" if os.name == "nt" else "zee")
    process = subprocess.Popen([str(binary), str(repo)], env={**os.environ, "ZEE_DATA": str(data)})
    try:
        deadline = time.monotonic() + 25
        while not list(data.glob("repo-*/root.json")):
            if process.poll() is not None or time.monotonic() > deadline:
                raise RuntimeError(f"Zee failed to open project (exit {process.poll()})")
            time.sleep(.2)
        time.sleep(2)
        assert process.poll() is None, "Zee exited after opening the project"
        print("Project opened and process stayed alive.")
    finally:
        if process.poll() is None:
            process.terminate()
        process.wait(timeout=10)
