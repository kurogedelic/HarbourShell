#!/usr/bin/env python3
"""Check a .deb against the Cardputer Zero App Store's rules before submitting it.

    python3 packaging/store/check_store_deb.py dist/arm64/harbour_<ver>_arm64.deb [meta.json]

The rules follow the store's own checks (CardputerZero/packages, .github/scripts:
install_path_policy.py, store_meta_policy.py, validate-package-pr.sh) as read on 2026-12-02;
see packaging/store/README.md. Needs dpkg-deb (Debian / Docker) or ar + tar (macOS).
Exit 0 when nothing fails; warnings do not fail.
"""

import io
import json
import os
import re
import struct
import subprocess
import sys
import tarfile
import tempfile
import zlib

FAIL, WARN = [], []


def fail(m):
    FAIL.append(m)


def warn(m):
    WARN.append(m)


def ar_members(path):
    """The members of an ar archive (a .deb): name -> bytes."""
    out = {}
    with open(path, "rb") as f:
        if f.read(8) != b"!<arch>\n":
            raise ValueError("not an ar archive")
        while True:
            h = f.read(60)
            if len(h) < 60:
                break
            name = h[:16].decode().strip().rstrip("/")
            size = int(h[48:58].decode().strip())
            data = f.read(size)
            if size % 2:
                f.read(1)
            out[name] = data
    return out


def open_tar(name, data):
    if name.endswith(".zst"):
        r = subprocess.run(["zstd", "-dc"], input=data, capture_output=True)
        if r.returncode != 0:
            raise ValueError("zstd is needed for " + name)
        data, mode = r.stdout, "r:"
    else:
        mode = "r:*"
    return tarfile.open(fileobj=io.BytesIO(data), mode=mode)


def png_size(b):
    if b[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    return struct.unpack(">II", b[16:24])


DANGER = [r"\brm\s+-[a-z]*r[a-z]*\s+/(\s|$|etc\b|usr\b|var\b|home\b|boot\b|lib\b)", r"(curl|wget)[^|\n]*\|\s*(ba)?sh", r"\bmkfs", r"/etc/(passwd|shadow|sudoers)", r"\bdd\b[^\n]*of=/dev/"]
ALIAS = ("bin/", "sbin/", "lib/", "lib32/", "lib64/", "libx32/")


def path_ok(p, pkg):
    """True when the store allows a file at p (no leading ./ or /)."""
    starts = lambda s: s.startswith(pkg)
    parts = p.split("/")
    if p.startswith("usr/local/") or any(p.startswith(a) for a in ALIAS):
        return False
    if p.startswith("usr/share/APPLaunch/") or p.startswith("usr/share/doc/"):
        return True
    if len(parts) == 3 and parts[:2] == ["usr", "bin"]:
        return starts(parts[2])
    for root in (["usr", "share"], ["usr", "lib"], ["var", "lib"]):
        if parts[:2] == root and len(parts) >= 4:
            if parts[2] == "systemd" and parts[3] == "system" and len(parts) == 5:
                return starts(parts[4])
            return starts(parts[2])
    if parts[0] == "opt" and len(parts) >= 3:
        return starts(parts[1])
    if parts[0] == "etc" and len(parts) >= 3:
        if parts[1] in ("default", "logrotate.d", "tmpfiles.d", "sysctl.d", "modules-load.d"):
            return starts(parts[2])
        return starts(parts[1])
    if parts[:3] == ["lib", "systemd", "system"]:
        return False
    return False


def main():
    deb = sys.argv[1]
    meta_path = sys.argv[2] if len(sys.argv) > 2 else None
    m = ar_members(deb)
    ctrl_name = next((n for n in m if n.startswith("control.tar")), None)
    data_name = next((n for n in m if n.startswith("data.tar")), None)
    if not ctrl_name or not data_name:
        fail("not a .deb: no control / data archive")
        return report()
    ctrl = open_tar(ctrl_name, m[ctrl_name])
    control, scripts = "", {}
    for ti in ctrl.getmembers():
        n = os.path.basename(ti.name)
        if not ti.isfile():
            continue
        text = ctrl.extractfile(ti).read().decode(errors="replace")
        if n == "control":
            control = text
        elif n in ("preinst", "postinst", "prerm", "postrm"):
            scripts[n] = text
    fields = dict(re.findall(r"^([A-Za-z-]+):\s*(.*)$", control, re.M))
    pkg = fields.get("Package", "")
    if not re.fullmatch(r"[a-z0-9][a-z0-9.+-]+", pkg):
        fail(f"Package name {pkg!r} is not [a-z0-9][a-z0-9.+-]+")
    if fields.get("Architecture") not in ("arm64", "all"):
        fail(f"Architecture is {fields.get('Architecture')!r}, not arm64 / all")
    mt = fields.get("Maintainer", "").strip().lower()
    if not mt or mt in ("m5stack", "your name", "todo") or re.search(r"@m5stack\.com|@example\.|\.invalid", mt):
        fail(f"Maintainer {fields.get('Maintainer')!r} is a template value")
    for f in ("Version", "Description"):
        if not fields.get(f):
            fail(f"control has no {f}")
    base = os.path.basename(deb)
    if base != f"{pkg}_{fields.get('Version', '')}_{fields.get('Architecture', '')}.deb":
        warn(f"file name {base} is not <pkg>_<version>_<arch>.deb (the store renames it)")
    for n, text in scripts.items():
        for pat in DANGER:
            if re.search(pat, text):
                fail(f"{n} has a pattern the store refuses: {pat}")
    data = open_tar(data_name, m[data_name])
    files = {}
    desktops = []
    for ti in data.getmembers():
        p = ti.name.lstrip("./")
        if not p:
            continue
        if ti.isdev() or ti.ischr() or ti.isblk() or ti.isfifo():
            fail(f"device file {p}")
        if ti.mode & 0o6000:
            fail(f"setuid / setgid {p}")
        if ti.isdir():
            continue
        if not path_ok(p, pkg):
            fail(f"path not allowed for package {pkg!r}: {p}")
        if p.endswith(".service") and not p.startswith("usr/share/"):
            body = data.extractfile(ti).read().decode(errors="replace") if ti.isfile() else ""
            if not (re.search(r"^User=(?!root\s*$)\S+", body, re.M) or re.search(r"^DynamicUser=yes", body, re.M)):
                fail(f"{p}: a system unit needs a User= other than root, or DynamicUser=yes")
        if ti.isfile():
            files[p] = ti
            if p.startswith("usr/share/APPLaunch/applications/") and p.endswith(".desktop"):
                desktops.append(p)
    if not desktops:
        fail("no usr/share/APPLaunch/applications/*.desktop")
    for d in desktops:
        text = data.extractfile(files[d]).read().decode(errors="replace")
        kv = dict(re.findall(r"^([A-Za-z\[\]]+)=(.*)$", text, re.M))
        ex = kv.get("Exec", "")
        if len(ex) > 512 or re.search(r"[|&;<>`$\n]", ex):
            fail(f"{d}: Exec has a character APPLaunch refuses: {ex!r}")
        prog = ex.split()[0] if ex.split() else ""
        if prog not in ("bash", "sh", "python3", "vim", "vi", "nano") and prog.lstrip("/") not in files:
            fail(f"{d}: Exec program {prog!r} is not in the package")
        icon = kv.get("Icon", "")
        if icon and not icon.startswith("/"):
            icon = "usr/share/APPLaunch/" + icon
        if icon and icon.lstrip("/") not in files:
            fail(f"{d}: Icon {kv.get('Icon')!r} is not in the package")
    size = os.path.getsize(deb)
    if size > 80 * 1024 * 1024:
        fail(f"{size} bytes: over the 80 MB the web portal takes")
    if meta_path:
        check_meta(meta_path)
    return report(pkg, size, len(files))


CATEGORIES = {"System Tools", "Development", "Hardware & IoT", "Security", "Radio & Comms", "AI", "Creative & Office", "Media", "Games", "Emulators", "Education", "Lifestyle", "Other"}
PERMS = {"camera", "microphone", "imu", "network", "additional_hardware", "background_service", "external_display"}


def check_meta(path):
    d = json.load(open(path))
    here = os.path.dirname(path)
    for k in ("title", "summary", "categories", "screenshots", "icon", "author", "license", "share_code", "permissions"):
        if k not in d:
            fail(f"meta.json: no {k}")
    if len(d.get("summary", "")) > 80:
        fail(f"meta.json: summary is {len(d['summary'])} characters (80 at most)")
    cats = d.get("categories", [])
    if not (1 <= len(cats) <= 2) or any(c not in CATEGORIES for c in cats):
        fail(f"meta.json: categories {cats} (1-2 of the store's list)")
    sc = d.get("share_code", "")
    if not re.fullmatch(r"[A-Za-z0-9]{4}", sc) or sc.upper() in ("TEMP", "TODO", "YOUR", "XXXX", "MYAP"):
        fail(f"meta.json: share_code {sc!r}")
    p = d.get("permissions", {})
    if set(p) != PERMS or not all(isinstance(v, bool) for v in p.values()):
        fail(f"meta.json: permissions must be exactly {sorted(PERMS)}, true / false")
    if not d.get("author", {}).get("display_name"):
        fail("meta.json: author.display_name")
    shots = d.get("screenshots", [])
    if not (1 <= len(shots) <= 6):
        fail(f"meta.json: {len(shots)} screenshots (1-6)")
    for s in shots:
        if not s.startswith("screenshots/"):
            fail(f"meta.json: screenshot path {s} (screenshots/<name>)")
        f = os.path.join(here, s)
        if not os.path.exists(f):
            fail(f"meta.json: {s} is missing")
        elif png_size(open(f, "rb").read(32)) != (320, 170):
            fail(f"{s}: not a 320 x 170 PNG")
    icon = os.path.join(here, d.get("icon", ""))
    if not os.path.isfile(icon):
        fail(f"meta.json: icon {d.get('icon')} is missing")
    else:
        sz = png_size(open(icon, "rb").read(32))
        if not sz or sz[0] != sz[1] or not (128 <= sz[0] <= 512):
            fail(f"icon {d.get('icon')}: {sz} (a square PNG, 128-512 px)")
    src = d.get("source_repo")
    if src and (not re.match(r"https?://", src) or "Template" in src):
        fail(f"meta.json: source_repo {src}")


def report(pkg="", size=0, n=0):
    for w in WARN:
        print("warn:", w)
    for f in FAIL:
        print("FAIL:", f)
    print(f"{pkg or '?'}: {n} files, {size} bytes: " + ("OK" if not FAIL else f"{len(FAIL)} problem(s)"))
    return 1 if FAIL else 0


if __name__ == "__main__":
    sys.exit(main())
