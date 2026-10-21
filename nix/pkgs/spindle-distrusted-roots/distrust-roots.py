# drops distrusted roots from the trust stores in a rootfs, then fails if any
# copy of them is left anywhere in it, so a rootfs bump can't bring them back

import argparse
import base64
import hashlib
import os
import re
import struct
import sys

PEM_RE = re.compile(rb"-----BEGIN (CERTIFICATE|TRUSTED CERTIFICATE)-----\r?\n(.*?)-----END \1-----\r?\n?", re.S)
EFI_CERT_X509 = bytes.fromhex("a159c0a5e494a74a87b5ab155c2bf072")
JKS_MAGIC = b"\xfe\xed\xfe\xed"
JKS_PASSWORD = "changeit"


def first_tlv(der):
    # a TRUSTED CERTIFICATE is the cert followed by openssl's trust settings
    n = der[1]
    if n < 0x80:
        return der[: 2 + n]
    size = int.from_bytes(der[2 : 2 + (n & 0x7F)], "big")
    return der[: 2 + (n & 0x7F) + size]


def fingerprint(der):
    return hashlib.sha256(first_tlv(der)).hexdigest()


def load_roots(path):
    roots = {}
    for name in sorted(os.listdir(path)):
        if name.endswith(".crt"):
            with open(os.path.join(path, name), "rb") as f:
                for m in PEM_RE.finditer(f.read()):
                    der = base64.b64decode(m.group(2))
                    roots[fingerprint(der)] = (name, der)
    if not roots:
        sys.exit(f"no roots in {path}")
    return roots


def filter_pem(data, roots):
    out, pos, found = [], 0, 0
    for m in PEM_RE.finditer(data):
        if fingerprint(base64.b64decode(m.group(2))) not in roots:
            continue
        # also drop the label comments p11-kit writes above each cert
        start = m.start()
        while True:
            prev = data.rfind(b"\n", 0, start - 1) + 1
            if start == 0 or not data[prev:start].startswith(b"#"):
                break
            start = prev
        out.append(data[pos:start])
        pos = m.end()
        found += 1
    out.append(data[pos:])
    return b"".join(out), found


def filter_edk2(data, roots):
    out, pos, found = [], 0, 0
    while pos < len(data):
        guid = data[pos : pos + 16]
        list_size, header_size, sig_size = struct.unpack_from("<III", data, pos + 16)
        sigs_at = pos + 28 + header_size
        sigs = [data[i : i + sig_size] for i in range(sigs_at, pos + list_size, sig_size)]
        if guid == EFI_CERT_X509:
            kept = [s for s in sigs if fingerprint(s[16:]) not in roots]
            found += len(sigs) - len(kept)
            sigs = kept
        if sigs:
            header = data[pos + 28 : sigs_at]
            size = 28 + header_size + sig_size * len(sigs)
            out.append(guid + struct.pack("<III", size, header_size, sig_size) + header + b"".join(sigs))
        pos += list_size
    return b"".join(out), found


def jks_digest(body):
    return hashlib.sha1(JKS_PASSWORD.encode("utf-16-be") + b"Mighty Aphrodite" + body).digest()


def filter_jks(data, roots):
    body, digest = data[:-20], data[-20:]
    if jks_digest(body) != digest:
        sys.exit(f"jks keystore isn't sealed with the default password {JKS_PASSWORD!r}")
    version, count = struct.unpack_from(">II", body, 4)
    pos, entries, found = 12, [], 0
    for _ in range(count):
        start = pos
        tag, alias_len = struct.unpack_from(">IH", body, pos)
        if tag != 2:
            sys.exit("jks keystore has a private key entry, only trusted certs are supported")
        pos += 6 + alias_len + 8
        (type_len,) = struct.unpack_from(">H", body, pos)
        pos += 2 + type_len
        (cert_len,) = struct.unpack_from(">I", body, pos)
        pos += 4
        der = body[pos : pos + cert_len]
        pos += cert_len
        if fingerprint(der) in roots:
            found += 1
        else:
            entries.append(body[start:pos])
    body = JKS_MAGIC + struct.pack(">II", version, len(entries)) + b"".join(entries)
    return body + jks_digest(body), found


def filter_file(data, roots):
    if data.startswith(JKS_MAGIC):
        return filter_jks(data, roots)
    if data.startswith(EFI_CERT_X509):
        return filter_edk2(data, roots)
    return filter_pem(data, roots)


def resolve(rootfs, path):
    # symlinks in the rootfs point at absolute paths of the guest
    for _ in range(40):
        if not os.path.islink(path):
            return path
        target = os.readlink(path)
        path = os.path.join(rootfs, target.lstrip("/")) if target.startswith("/") else os.path.join(os.path.dirname(path), target)
    sys.exit(f"symlink loop at {path}")


def rel(rootfs, path):
    return "/" + os.path.relpath(path, rootfs)


def distrust(rootfs, store, roots, removed):
    path = os.path.join(rootfs, store.lstrip("/"))
    real = resolve(rootfs, path)
    if not os.path.exists(real):
        sys.exit(f"trust store {store} is missing from the rootfs")
    if os.path.isdir(real):
        # drop_dangling cleans up the hash symlinks that pointed at these
        for name in sorted(os.listdir(real)):
            entry = os.path.join(real, name)
            if not os.path.islink(entry) and os.path.isfile(entry):
                with open(entry, "rb") as f:
                    if filter_pem(f.read(), roots)[1]:
                        os.remove(entry)
                        removed.add(entry)
                        print(f"distrust-roots: removed {rel(rootfs, entry)}")
        return
    with open(real, "rb") as f:
        data, found = filter_file(f.read(), roots)
    if found:
        os.chmod(real, os.stat(real).st_mode | 0o200)
        with open(real, "wb") as f:
            f.write(data)
    print(f"distrust-roots: dropped {found} cert(s) from {store}")


def drop_dangling(rootfs, removed):
    for dirpath, dirnames, filenames in os.walk(rootfs):
        for name in filenames + dirnames:
            entry = os.path.join(dirpath, name)
            if os.path.islink(entry) and resolve(rootfs, entry) in removed:
                os.remove(entry)


def read_any(path):
    # the rootfs keeps modes like 0000 on /etc/shadow
    mode = os.stat(path).st_mode
    if mode & 0o400:
        with open(path, "rb") as f:
            return f.read()
    os.chmod(path, mode | 0o400)
    try:
        with open(path, "rb") as f:
            return f.read()
    finally:
        os.chmod(path, mode)


def scan(rootfs, roots, allow):
    # look for the der and for the first base64 line every pem copy starts with
    needles = {}
    for name, der in roots.values():
        needles[der] = name
        needles[base64.b64encode(der[:48])] = name
    single = os.path.isfile(rootfs)
    paths = [rootfs] if single else (os.path.join(d, f) for d, _, fs in os.walk(rootfs) for f in fs)
    bad = []
    for path in paths:
        if os.path.islink(path) or not os.path.isfile(path):
            continue
        shown = rootfs if single else rel(rootfs, path)
        if any(shown == a or shown.startswith(a.rstrip("/") + "/") for a in allow):
            continue
        data = read_any(path)
        if data.startswith(JKS_MAGIC) or data.startswith(EFI_CERT_X509):
            if filter_file(data, roots)[1]:
                bad.append(shown)
            continue
        for needle, name in needles.items():
            if needle in data:
                bad.append(f"{shown} ({name})")
    if bad:
        sys.exit("distrusted roots are still in:\n  " + "\n  ".join(bad))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--roots", required=True, help="dir of the distrusted root certs")
    p.add_argument("--allow", action="append", default=[], help="path where the roots may stay (blocklists)")
    p.add_argument("rootfs", help="rootfs dir, or a single bundle to check")
    p.add_argument("stores", nargs="*", help="trust stores in the rootfs to drop the roots from")
    args = p.parse_args()

    roots = load_roots(args.roots)
    for fp, (name, _) in roots.items():
        print(f"distrust-roots: {name} sha256 {fp}")
    removed = set()
    for store in args.stores:
        distrust(args.rootfs, store, roots, removed)
    if removed:
        drop_dangling(args.rootfs, removed)
    scan(args.rootfs, roots, args.allow)


main()
