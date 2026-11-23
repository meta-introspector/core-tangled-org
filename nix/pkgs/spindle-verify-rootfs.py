import mmap
import os
import re
import stat
import subprocess
import sys
from collections import deque
from pathlib import Path, PurePosixPath

STORE = "/nix/store"
STORE_PATH = re.compile(rb"/nix/store/[0-9a-df-np-sv-z]{32}-[a-zA-Z0-9+._?=-]+(?:/[a-zA-Z0-9+._?=-]+)*")
DEFAULT_LIB_DIRS = ("/lib64", "/usr/lib64", "/lib", "/usr/lib")
SCRUBBED_STORE_PREFIX = STORE + "/" + "e" * 32 + "-"


class GuestRoot:
    def __init__(self, base, store):
        self.base = base
        self.store = store
        self.store_lib_dirs = tuple(
            f"{STORE}/{linker.parent.relative_to(store).as_posix()}"
            for linker in sorted(store.glob("*-glibc-*/lib/ld-linux-x86-64.so.2"))
        )

    def backing_path(self, path):
        if path == STORE or path.startswith(STORE + "/"):
            return self.store / path[len(STORE):].lstrip("/")
        return self.base / path.lstrip("/")

    def resolve(self, path):
        parts = deque(path.split("/"))
        parent = []
        links = 0
        while parts:
            part = parts.popleft()
            if part in ("", "."):
                continue
            if part == "..":
                if parent:
                    parent.pop()
                continue
            candidate = "/" + "/".join([*parent, part])
            actual = self.backing_path(candidate)
            mode = actual.lstat().st_mode
            if not stat.S_ISLNK(mode):
                if parts and not stat.S_ISDIR(mode):
                    raise NotADirectoryError(candidate)
                parent.append(part)
                continue
            links += 1
            if links > 40:
                raise OSError(f"too many symlinks resolving {path}")
            target = os.readlink(actual)
            if target.startswith("/"):
                parent.clear()
            parts.extendleft(reversed(target.split("/")))
        return self.backing_path("/" + "/".join(parent))

    def exists(self, path):
        try:
            self.resolve(path)
        except OSError:
            return False
        return True

    def entries(self):
        for root, prefix in ((self.base, ""), (self.store, STORE)):
            def fail(error):
                raise error

            for directory, dirs, files in os.walk(root, onerror=fail):
                for name in sorted(dirs + files):
                    path = Path(directory) / name
                    yield prefix + "/" + path.relative_to(root).as_posix(), path


def elf_dependencies(guest, name, path):
    output = subprocess.check_output(
        ["readelf", "--wide", "-l", "-d", path], text=True,
        env={**os.environ, "LC_ALL": "C"},
    )
    for interp in re.findall(r"Requesting program interpreter: (.*?)\]", output):
        if not guest.exists(interp):
            yield f"missing ELF interpreter {interp}"

    paths = dict(re.findall(r"\((RPATH|RUNPATH)\).*?\[(.*?)\]", output))
    runpath = [p for p in paths.get("RUNPATH", paths.get("RPATH", "")).split(":") if p]
    dirs = []
    for directory in runpath:
        for token, value in (("ORIGIN", str(PurePosixPath(name).parent)), ("LIB", "lib64"), ("PLATFORM", "x86_64")):
            directory = directory.replace("${" + token + "}", value).replace("$" + token, value)
        if not directory.startswith("/"):
            yield f"unresolved ELF search directory {directory}"
            continue
        if directory.startswith(SCRUBBED_STORE_PREFIX):
            continue
        if directory.startswith(STORE + "/") and not guest.exists(directory):
            yield f"missing ELF search directory {directory}"
        dirs.append(directory)

    default_dirs = guest.store_lib_dirs if name.startswith(STORE + "/") else DEFAULT_LIB_DIRS
    # systemd and hawkey plugins rely on libraries already loaded by their parent
    if name.startswith("/usr/lib64/systemd/"):
        dirs.append("/usr/lib64/systemd")
    if name.endswith("/site-packages/hawkey/test/_hawkey_test.so"):
        dirs.append(str(PurePosixPath(name).parent.parent))
    for library in re.findall(r"\(NEEDED\).*?\[(.*?)\]", output):
        candidates = [library] if "/" in library else [f"{d}/{library}" for d in (*dirs, *default_dirs)]
        if not any(p.startswith("/") and guest.exists(p) for p in candidates):
            yield f"missing ELF dependency {library} (searched {', '.join(candidates)})"


def script_dependencies(guest, name, data):
    targets = set()
    curl_config = name.endswith("/bin/curl-config")
    for line in iter(data.readline, b""):
        line = line.lstrip()
        if line.startswith(b"#") and not line.startswith(b"#!"):
            continue
        if curl_config and line.startswith(b"echo \" '--disable-dependency-tracking' '--prefix="):
            continue
        targets.update(os.fsdecode(m[0]) for m in STORE_PATH.finditer(line))
    for target in sorted(targets):
        if not guest.exists(target):
            yield f"missing store path {target}"


def verify_file(guest, name, path, mode):
    if stat.S_ISLNK(mode):
        target = os.readlink(path)
        if (name.startswith(STORE + "/") or "/nix/store" in target or name.startswith("/usr/local/bin/")) and not guest.exists(name):
            yield f"dangling symlink to {target}"
        return
    if not stat.S_ISREG(mode) or path.stat().st_size == 0:
        return

    readable = mode & stat.S_IRUSR
    if not readable:
        path.chmod(mode | stat.S_IRUSR)
    try:
        with path.open("rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as data:
            elf = data[:4] == b"\x7fELF"
            script = data[:2] == b"#!"
            if script:
                shebang = data[:256].splitlines()[0][2:].split()
                if shebang:
                    interp = os.fsdecode(shebang[0])
                    example = name.startswith(STORE + "/") and (
                        "/share/git/contrib/" in name or name.endswith(".sample")
                    )
                    if (interp.startswith(STORE + "/") or (mode & 0o111 and not example)) and not guest.exists(interp):
                        yield f"missing script interpreter {interp}"
            if script or name.endswith(".sh"):
                yield from script_dependencies(guest, name, data)
            # check elf loader metadata rather than raw strings, which include docs and flags
            if elf:
                yield from elf_dependencies(guest, name, path)
    finally:
        if not readable:
            path.chmod(mode)


def main(base, store):
    guest = GuestRoot(Path(base), Path(store))
    errors = 0
    for name, path in guest.entries():
        for error in verify_file(guest, name, path, path.lstat().st_mode):
            print(f"{name}: {error}", file=sys.stderr)
            errors += 1
    if errors:
        sys.exit(f"spindle rootfs verification failed ({errors} unresolved references)")


if __name__ == "__main__":
    main(*sys.argv[1:])
