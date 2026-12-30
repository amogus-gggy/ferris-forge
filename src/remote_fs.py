"""Sent over stdin to python3 -I -B. Never installed on the target."""
import hashlib
import json
import os
import re
import stat
import sys
import tempfile

stream = sys.stdin.buffer
out = sys.stdout.buffer
limit = 8 << 20
skip = {".git", ".venv", "__pycache__", "target", "node_modules", ".idea"}
versions = {}


def emit(value, data=b""):
    out.write(json.dumps(value, ensure_ascii=True).encode() + b"\n")
    out.write(data)


def path(name):
    if not name or any(c in skip or c in ("", ".", "..") for c in name.split("/")):
        raise ValueError("Invalid workspace path")
    p = os.path.join(root, name)
    if os.path.realpath(p) != p:
        raise ValueError("Symlinks are not supported")
    return p


def stamp(info):
    return info.st_ino, info.st_mtime_ns, info.st_ctime_ns, info.st_size


def read(p):
    with open(os.open(p, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as f:
        if not stat.S_ISREG(os.fstat(f.fileno()).st_mode):
            raise ValueError("Not a regular file")
        data = f.read(limit + 1)
        if len(data) > limit:
            raise ValueError("File exceeds 8 MiB")
        return data


def walk():
    for folder, dirs, files in os.walk(root):
        dirs[:] = [d for d in dirs if d not in skip and not os.path.islink(os.path.join(folder, d))]
        for name in files:
            p = os.path.join(folder, name)
            if name not in skip and stat.S_ISREG(os.lstat(p).st_mode):
                yield os.path.relpath(p, root)
        if not files and not dirs and folder != root:
            yield os.path.relpath(folder, root) + "/"


def scan():
    names = []
    for name in walk():
        if len(names) >= 100000:
            raise ValueError("Open a smaller folder (100000 entries maximum)")
        names.append(name)
    return ["tree", root, names, os.path.exists(os.path.join(root, ".git"))]


def search(query, regex, case, scope, opened):
    pattern = re.compile(query if regex else re.escape(query), 0 if case else re.I)
    hits = []
    for name in walk():
        if name.endswith("/") or name in opened or (scope and not name.startswith(scope + "/")):
            continue
        try:
            text = read(path(name)).decode("utf-8-sig")
        except (OSError, ValueError):
            continue
        if "\0" in text:
            continue
        for i, line in enumerate(text.splitlines()):
            for m in pattern.finditer(line):
                col = len(line[:m.start()].encode("utf-16-le")) // 2
                hits.append([name, i, col, line[:160]])
                if len(hits) == 1000:
                    return ["hits", hits]
    return ["hits", hits]


def save(name, expected, data):
    p = path(name)
    info = os.lstat(p)
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or not os.access(p, os.W_OK):
        raise ValueError("Cannot safely replace " + name)
    if hashlib.sha256(read(p)).hexdigest() != expected:
        raise ValueError("Changed on server: " + name)
    tmp = tempfile.NamedTemporaryFile(dir=os.path.dirname(p), delete=False)
    try:
        with tmp:
            if os.geteuid() == 0:
                os.fchown(tmp.fileno(), info.st_uid, info.st_gid)
            tmp.write(data)
            tmp.flush()
            os.fchmod(tmp.fileno(), info.st_mode & 0o777)
            os.fsync(tmp.fileno())
        if stamp(os.lstat(p)) != stamp(info):
            raise ValueError("Changed during save: " + name)
        os.replace(tmp.name, p)
        versions[name] = stamp(os.lstat(p))
    finally:
        if os.path.exists(tmp.name):
            os.unlink(tmp.name)


for line in stream:
    op = None
    try:
        op, *args = json.loads(line)
        if op in ("open", "create"):
            if op == "create":
                os.mkdir(args[0])
            os.chdir(args[0])
            root = os.getcwd()
            emit(scan())
        elif op == "preview":
            os.chdir(args[0])
            root = os.getcwd()
            data = read(path(args[1]))
            emit(["file", len(data)], data)
        elif op == "scan":
            emit(scan())
        elif op == "search":
            emit(search(*args))
        elif op == "read":
            p = path(args[0])
            version = stamp(os.lstat(p))
            data = read(p)
            versions[args[0]] = version
            emit(["file", len(data)], data)
        elif op == "check":
            changed = []
            for name in args[0]:
                try:
                    version = stamp(os.lstat(path(name)))
                except (ValueError, OSError):
                    version = None
                if versions.get(name) != version:
                    changed.append(name)
            emit(["changed", changed])
        elif op == "save":
            name, expected, n = args
            data = stream.read(n)
            if len(data) != n or n > limit:
                raise ValueError("Invalid file length")
            save(name, expected, data)
            emit(["saved"])
        elif op == "new":
            p = path(args[0])
            if args[1]:
                os.mkdir(p)
            else:
                open(p, "xb").close()
            emit(scan())
        elif op == "move":
            old, new = map(path, args)
            if os.path.lexists(new):
                raise FileExistsError(new)
            os.rename(old, new)
            emit(scan())
        else:
            raise ValueError("Unknown request")
    except Exception as error:
        missing = op == "open" and isinstance(error, FileNotFoundError)
        emit(["error", str(error), missing])
    out.flush()
