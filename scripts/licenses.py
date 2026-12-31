#!/usr/bin/env python3
"""Writes the list behind Settings → Licenses: every piece of other people's
software and data that ships in the app, with its license texts.

  scripts/licenses.py ios|android          write the file (commit it)
  scripts/licenses.py ios|android --check  fail when the committed file is out of date

Run again after dependencies change. Sources: cargo tree / cargo metadata for the
device target (no build, dev or proc-macro crates), the C code nostrdb's build.rs
compiles, on Android also the releaseRuntimeClasspath of Gradle, and the license
files inside those packages. scripts/licenses/texts holds the texts that upstream
does not put in the package (where each is from: EXTRA_TEXTS below).

Output: {"items": [{name, version, license, url, texts: [index]}], "texts": [...]};
the first item is Nosnya itself. A license that is not in KNOWN, or a package without
a license text, stops the script: look at it by hand, never guess.
"""
import io
import json
import os
import pathlib
import re
import subprocess
import sys
import tarfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
TEXTS = ROOT / "scripts/licenses/texts"
TARGETS = {
    "ios": ("aarch64-apple-ios", ROOT / "ios/Nosnya/licenses.json"),
    "android": ("aarch64-linux-android", ROOT / "android/app/src/main/assets/licenses.json"),
}

# In order of preference where a package lets us choose: (words in the file name, words in the text)
KNOWN = {
    "MIT": ("MIT", "Permission is hereby granted, free of charge"),
    "ISC": ("ISC", "Permission to use, copy, modify, and"),
    "Zlib": ("ZLIB", "This software is provided 'as-is'"),
    "BSD-2-Clause": ("BSD", "Redistribution and use in source and binary forms"),
    "BSD-3-Clause": ("BSD", "Redistribution and use in source and binary forms"),
    "Apache-2.0": ("APACHE", "Apache License"),
    "Unicode-3.0": ("UNICODE", "UNICODE LICENSE V3"),
    "CC0-1.0": ("CC0", "CC0 1.0 Universal"),
    "MPL-2.0": ("MPL", "Mozilla Public License"),
}

# Texts missing from the published package, from the upstream repository at the
# published commit or tag: package → (its license as published, files, license shown)
EXTRA_TEXTS = {
    # dropbox/rust-alloc-no-stdlib
    "alloc-stdlib": ("BSD-3-Clause", ["alloc-stdlib.txt"]),
    # rust-bitcoin/rust-bitcoin
    "bitcoin-consensus-encoding": ("CC0-1.0", ["CC0-1.0.txt"]),
    "bitcoin-internals": ("CC0-1.0", ["CC0-1.0.txt"]),
    "bitcoin_hashes": ("CC0-1.0", ["CC0-1.0.txt"]),
    # google/flatbuffers
    "flatbuffers": ("Apache-2.0", ["Apache-2.0.txt"]),
    # jni-rs/jni-rs
    "jni": ("MIT OR Apache-2.0", ["jni.txt"], "MIT"),
    # rustls/rustls-platform-verifier (also its Kotlin half, copied into android/app/src/main/java/org/rustls)
    "rustls-platform-verifier-android": ("MIT OR Apache-2.0", ["rustls-platform-verifier.txt"], "MIT"),
    # mozilla/uniffi-rs
    "uniffi": ("MPL-2.0", ["MPL-2.0.txt"]),
    "uniffi_core": ("MPL-2.0", ["MPL-2.0.txt"]),
    "uniffi_meta": ("MPL-2.0", ["MPL-2.0.txt"]),
    "uniffi_pipeline": ("MPL-2.0", ["MPL-2.0.txt"]),
    # NoXF/libwebp-sys has no license file or copyright line, only "MIT" in Cargo.toml
    "libwebp-sys": ("MIT", ["MIT.txt"]),
}

# Maven packages: what goes with the license named in the POM (upstream NOTICE files,
# and other people's code inside), and packages whose POM names none
MAVEN_EXTRA = {
    "org.jetbrains.kotlin:kotlin-stdlib": ["kotlin-notice.txt", "kotlin-boost.txt"],
    "org.jetbrains.kotlinx:kotlinx-coroutines-core-jvm": ["kotlinx-coroutines-notice.txt"],
    "org.jetbrains.kotlinx:kotlinx-coroutines-android": ["kotlinx-coroutines-notice.txt"],
    "com.google.zxing:core": ["zxing-notice.txt"],
    # the public suffix list inside is MPL-2.0 (its NOTICE is in the jar)
    "com.squareup.okhttp3:okhttp": ["MPL-2.0.txt"],
    # libffi is linked into libjnidispatch.so
    "net.java.dev.jna:jna": ["libffi.txt"],
    # protocolbuffers/protobuf
    "com.google.protobuf:protobuf-java": ["protobuf.txt"],
}
MAVEN_LICENSE = {
    "The Apache License, Version 2.0": "Apache-2.0",
    "The Apache Software License, Version 2.0": "Apache-2.0",
    "Apache License, Version 2.0": "Apache-2.0",
    "Apache 2.0": "Apache-2.0",
    "Apache-2.0": "Apache-2.0",
    "BSD-3-Clause": "BSD-3-Clause",
}

LICENSE_FILE = re.compile(r"(licen[sc]e|copying|unlicense|notice|copyright|patents)([-._].*)?$", re.I)
COPYRIGHT_LINE = re.compile(r"copyright\s*(\(c\)|©|\d{4}|author)", re.I)


def fail(message):
    sys.exit(f"licenses.py: {message}")


def read(path):
    return pathlib.Path(path).read_text(encoding="utf-8", errors="replace")


def tidy(text):
    """The same words without the fixed line width, which would wrap badly on a phone."""
    lines = [l.rstrip() for l in text.replace("\r", "").replace("\t", "    ").replace("\f", "").strip("\n").split("\n")]
    out, width = [], 0
    for line in lines:
        s = line.strip()
        starts = re.match(r"([-*•#=]|\(?[0-9a-zA-Z]{1,3}[.)]\s|copyright\b|https?:)", s, re.I)
        # narrow texts exist, but a short line after a copyright line is one of its own
        full = 55 if out and re.match(r"\s*(copyright|©)", out[-1], re.I) else 38
        if s and out and out[-1] and width >= full and not starts:
            out[-1] += " " + s
        else:
            out.append(line if len(line) - len(line.lstrip()) < 12 else s)
        width = len(line) if re.search(r"\w", line) else 0  # nothing joins a ruled line
    return re.sub(r"\n{3,}", "\n\n", "\n".join(out)).strip()


class Book:
    """The items, each distinct text kept once."""

    def __init__(self):
        self.items, self.texts, self.index = [], [], {}

    def text(self, raw):
        t = tidy(raw)
        key = re.sub(r"\s+", " ", t)
        if key not in self.index:
            self.index[key] = len(self.texts)
            self.texts.append(t)
        return self.index[key]

    def add(self, name, version, license, url, texts):
        if not texts:
            fail(f"no license text for {name} {version} ({license})")
        ids = list(dict.fromkeys(self.text(t) for t in texts))
        self.items.append({"name": name, "version": version, "license": license, "url": url or "", "texts": ids})


def own(name):
    return read(TEXTS / name)


# ---------- Rust crates ----------

def options(expression):
    """The ways to satisfy an SPDX expression, each a list of licenses that all apply."""
    tokens = re.findall(r"\(|\)|[^\s()]+", expression.replace("/", " OR "))

    def either():
        found = both()
        while tokens and tokens[0] == "OR":
            tokens.pop(0)
            found = found + both()
        return found

    def both():
        found = one()
        while tokens and tokens[0] == "AND":
            tokens.pop(0)
            right = one()
            found = [a + b for a in found for b in right]
        return found

    def one():
        t = tokens.pop(0)
        if t == "(":
            inside = either()
            tokens.pop(0)
            return inside
        if tokens and tokens[0] == "WITH":
            tokens.pop(0)
            t += " WITH " + tokens.pop(0)
        return [[t]]

    return either()


def license_files(folder):
    return sorted(f for f in folder.iterdir() if f.is_file() and LICENSE_FILE.match(f.name))


def text_for(license, files):
    word, phrase = KNOWN[license]
    named = sorted((f for f in files if word in f.name.upper()), key=lambda f: len(f.name))
    plain = [f for f in files if re.fullmatch(r"(licen[sc]e|copying)(\.(md|txt))?", f.name, re.I)]
    for f in named + plain:
        if phrase.lower() in re.sub(r"\s+", " ", read(f)).lower():
            return f
    return None


def crate_texts(name, expression, folder):
    """(license shown, texts) of a crate from its own files, None when they are missing."""
    files = license_files(folder)
    ways = [w for w in options(expression) if all(l in KNOWN for l in w)]
    if not ways:
        fail(f"{name}: license {expression} is not one of the known ones")
    order = list(KNOWN)
    for way in sorted(ways, key=lambda w: [order.index(l) for l in w]):
        chosen = [text_for(l, files) for l in way]
        if all(chosen):
            break
    else:
        return None
    # copyright statements and notices next to the license, whatever was chosen
    chosen += [f for f in files if re.match(r"(notice|copyright|patents)", f.name, re.I)]
    chosen += [f for f in files if re.match(r"copying", f.name, re.I) and COPYRIGHT_LINE.search(read(f))]
    return ", ".join(dict.fromkeys(way)), [read(f) for f in dict.fromkeys(chosen)]


def nested_texts(folder):
    """License files of other people's code inside a crate."""
    texts = []
    for sub in sorted(p for p in folder.rglob("*") if p.is_dir()):
        files = license_files(sub)
        mit = [f for f in files if "MIT" in f.name.upper()]
        texts += [read(f) for f in (mit or files)]
    return texts


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=ROOT / "core", check=True, stdout=subprocess.PIPE).stdout.decode()


def crates(book, target):
    tree = cargo("tree", "--locked", "-e", "normal,no-proc-macro", "--target", target, "--prefix", "none", "-f", "{p}")
    shipped = sorted({tuple(m.groups()) for m in re.finditer(r"^(\S+) v(\S+)", tree, re.M)})
    meta = json.loads(cargo("metadata", "--locked", "--format-version", "1", "--filter-platform", target))
    packages = {(p["name"], p["version"]): p for p in meta["packages"]}
    for name, version in shipped:
        if name == "nosnya-core":
            continue
        p = packages[(name, version)]
        folder = pathlib.Path(p["manifest_path"]).parent
        expression, url = p["license"] or "", p["repository"] or p["homepage"]
        if name == "nostrdb":
            nostrdb(book, version, url, folder)
            continue
        if name == "ring":
            # each file has its own; the LICENSE files together are the license
            book.add(name, version, "Apache-2.0, ISC, MIT, BSD-3-Clause", url,
                     [read(f) for f in license_files(folder)] + nested_texts(folder))
            continue
        found = crate_texts(name, expression, folder)
        if not found:
            extra = EXTRA_TEXTS.get(name)
            if not extra or extra[0] != expression:
                fail(f"no license text in {name} {version} ({expression}); check its repository {url}")
            texts = [own(t) for t in extra[1]]
            if name == "libwebp-sys":
                texts = [f"{name}: {', '.join(p['authors'])} (Cargo.toml)\n\n{texts[0]}"]
            found = extra[-1] if len(extra) > 2 else expression, texts
        shown, texts = found
        if name == "libwebp-sys":
            book.add(name, version, shown, url, texts)
            readme = re.search(r"v(\d+\.\d+\.\d+)", read(folder / "vendor/README.md"))
            book.add("libwebp", readme.group(1) if readme else "", "BSD-3-Clause", "https://chromium.googlesource.com/webm/libwebp", nested_texts(folder))
            continue
        book.add(name, version, shown, url, texts + nested_texts(folder))
        if name == "libsodium-sys-stable":
            libsodium(book, folder)


# ---------- C code ----------

def notices(sources):
    """The comments with a copyright line in these (name, text) sources, each once."""
    found = {}
    for _, text in sources:
        for comment in re.findall(r"/\*.*?\*/", text, re.S):
            if not COPYRIGHT_LINE.search(comment):
                continue
            lines = [re.sub(r"^\s*/?\*+/?\s?|\s*\**/?\s*$", "", l) for l in comment.split("\n")]
            t = "\n".join(lines).strip()
            found.setdefault(re.sub(r"\W+", " ", t), t)
    return ["\n\n".join(found.values())] if found else []


def libsodium(book, folder):
    """The library itself, built from the archive inside the crate."""
    sources, license, version = [], None, ""
    with tarfile.open(folder / "LATEST.tar.gz") as tar:
        for member in sorted(tar.getmembers(), key=lambda m: m.name):
            path = member.name.split("/", 1)[-1]
            if not member.isfile():
                continue
            if path in ("LICENSE", "configure.ac") or re.match(r"src/libsodium/.*\.[chS]$", path):
                text = tar.extractfile(member).read().decode("utf-8", "replace")
                if path == "LICENSE":
                    license = "\n".join(re.sub(r"^\s*/?\*+/?\s?", "", l) for l in text.split("\n"))
                elif path == "configure.ac":
                    version = re.search(r"AC_INIT\(\[libsodium\],\s*\[([^\]]+)", text).group(1)
                else:
                    sources.append((path, text))
    book.add("libsodium", version, "ISC, BSD-2-Clause, CC0-1.0", "https://github.com/jedisct1/libsodium",
             [license] + notices(sources) + [own("CC0-1.0.txt")])


def nostrdb(book, version, url, folder):
    """nostrdb and the C code its build.rs compiles, headers included."""
    build = re.sub(r"^\s*//.*$", "", read(folder / "build.rs"), flags=re.M)
    queue = re.findall(r'"(nostrdb/[^"]+\.c)"', build)
    include = re.findall(r'\.include\("(nostrdb/[^"]+)"\)', build)
    if "CCAN_LIKELY_DEBUG" in build:
        fail("nostrdb now builds ccan/htable (LGPL): see below")
    seen = set()
    while queue:
        path = os.path.normpath(queue.pop())
        if path in seen:
            continue
        seen.add(path)
        for name in re.findall(r'^\s*#\s*include\s*[<"]([^>"]+)[>"]', read(folder / path), re.M):
            # LGPL, and only read when CCAN_LIKELY_DEBUG is defined: not part of the app
            if path.endswith("likely/likely.c") and name == "ccan/htable/htable_type.h":
                continue
            for base in [os.path.dirname(path)] + include:
                if (folder / base / name).is_file():
                    queue.append(os.path.join(base, name))
                    break
    groups = {}
    for path in sorted(seen):
        m = re.match(r"nostrdb/(deps/[^/]+|ccan|src)/", path)
        groups.setdefault(m.group(1) if m else path, []).append(path)

    def sources(key):
        return [(p, read(folder / p)) for p in groups.pop(key)]

    deps = folder / "nostrdb/deps"
    # Cargo.toml still says GPL; the author changed the license to MIT (LICENSE, commit 31ea02a, 2024-05-28).
    # src/bolt11 is from Core Lightning; some files keep notices of their own.
    book.add("nostrdb", version, "MIT", url,
             [read(folder / "LICENSE"), read(folder / "nostrdb/LICENSE")] + notices(sources("src")) + [own("core-lightning.txt")])
    if "nostrdb/src/binmoji.c" in seen:
        # upstream (jb55/binmoji) says only "MIT" and names no copyright holder
        book.add("binmoji", "", "MIT", "https://github.com/jb55/binmoji", [own("MIT.txt")])
    lmdb = sources("deps/lmdb")
    numbers = dict(re.findall(r"#define MDB_VERSION_(MAJOR|MINOR|PATCH)\s+(\d+)", read(deps / "lmdb/lmdb.h")))
    book.add("LMDB", ".".join(numbers[k] for k in ("MAJOR", "MINOR", "PATCH")), "OLDAP-2.8", "https://www.symas.com/lmdb",
             [read(deps / "lmdb/COPYRIGHT"), read(deps / "lmdb/LICENSE")] + notices(lmdb))
    flatcc = re.search(r'FLATCC_VERSION_TEXT "([^"]+)"', read(deps / "flatcc/include/flatcc/flatcc_version.h"))
    book.add("flatcc", flatcc.group(1), "Apache-2.0, MIT, BSD-3-Clause, Zlib", "https://github.com/dvidelabs/flatcc",
             [read(deps / "flatcc/NOTICE"), read(deps / "flatcc/include/flatcc/portable/LICENSE")]
             + notices(sources("deps/flatcc")) + [read(deps / "flatcc/LICENSE")])
    book.add("libsecp256k1 (nostrdb)", "", "MIT", "https://github.com/bitcoin-core/secp256k1",
             [read(deps / "secp256k1/COPYING")] + notices(sources("deps/secp256k1")))
    ccan = sources("ccan")
    folders = sorted({os.path.dirname(p) for p, _ in ccan})
    allowed = {"MIT": "Permission is hereby granted, free of charge", "CC0-1.0": "Statement of Purpose"}
    texts = []
    for f in folders:
        t = read(folder / f / "LICENSE")
        if "\n" not in t.strip():  # a link in their repository, a file with its target in some copies
            t = read(folder / f / t.strip())
        if not any(phrase in t for phrase in allowed.values()):
            fail(f"{f} in nostrdb is neither MIT nor CC0")
        texts.append(t)
    book.add("CCAN", "", "MIT, CC0-1.0, BSD-2-Clause", "https://ccodearchive.net", notices(ccan) + texts)
    if groups:
        fail(f"nostrdb builds C code this script does not know: {sorted(groups)}")


# ---------- Android ----------

def maven(book):
    out = subprocess.run(["./gradlew", "-q", "-I", str(ROOT / "scripts/licenses/android-deps.init.gradle.kts"), ":app:licenseInputs"],
                         cwd=ROOT / "android", check=True, stdout=subprocess.PIPE).stdout.decode()
    deps = sorted({tuple(l.split("\t")[1:]) for l in out.splitlines() if l.startswith("DEP\t")})
    if not deps:
        fail("Gradle listed no dependencies")
    for name, version, names, url, file in deps:
        ids = [MAVEN_LICENSE[n] for n in names.split("|") if n in MAVEN_LICENSE]
        # JNA: LGPL or Apache, at our choice
        if not ids or (len(names.split("|")) > 1 and name != "net.java.dev.jna:jna"):
            fail(f"{name} {version}: license \"{names}\" needs a look")
        # the text has the copyright line, which the package may lack
        if ids[0] != "Apache-2.0" and name not in MAVEN_EXTRA:
            fail(f"{name} {version}: license text missing")
        book.add(name, version, ids[0], url, packed_texts(file) + [own(t) for t in MAVEN_EXTRA.get(name, [])] + ([own("Apache-2.0.txt")] if ids[0] == "Apache-2.0" else []))


def packed_texts(file):
    """NOTICE and other license files inside a jar or aar (the plain Apache text is added anyway)."""
    texts = []
    with zipfile.ZipFile(file) as z:
        for entry in sorted(set(z.namelist())):
            base = entry.rsplit("/", 1)[-1]
            if base == "classes.jar":
                texts += packed_texts(io.BytesIO(z.read(entry)))
            elif LICENSE_FILE.match(base) and not base.endswith(".class"):
                t = z.read(entry).decode("utf-8", "replace")
                if "TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION" not in t:
                    texts.append(t)
    return texts


# ---------- everything ----------

def generate(platform):
    book = Book()
    book.add("のすにゃ", "", "MIT", "https://github.com/kojira/nosnya", [read(ROOT / "LICENSE")])
    rest = Book()
    rest.texts, rest.index = book.texts, book.index
    crates(rest, TARGETS[platform][0])
    rest.add("Rust standard library", "", "MIT, Apache-2.0 WITH LLVM-exception, Unicode-3.0, Zlib", "https://github.com/rust-lang/rust", [own("rust-std.txt")])
    # names and keywords of the emoji picker (EmojiCatalog.swift, emoji_catalog.tsv)
    rest.add("Unicode emoji data, CLDR", "", "Unicode-3.0", "https://github.com/unicode-org/cldr", [own("unicode.txt")])
    if platform == "android":
        maven(rest)
        icons = read(ROOT / "android/app/src/main/java/io/kojira/nosnya/Phosphor.kt")
        rest.add("Phosphor Icons", re.search(r"Phosphor Icons (\d[\d.]*\d)", icons).group(1), "MIT", "https://phosphoricons.com", [own("phosphor.txt")])
    rest.items.sort(key=lambda i: (i["name"].lower(), i["version"]))
    return json.dumps({"items": book.items + rest.items, "texts": book.texts}, ensure_ascii=False, indent=0) + "\n"


def main():
    args = sys.argv[1:]
    if not args or args[0] not in TARGETS or args[1:] not in ([], ["--check"]):
        sys.exit(__doc__)
    out = TARGETS[args[0]][1]
    new = generate(args[0])
    if args[1:]:
        if not out.is_file() or read(out) != new:
            fail(f"{out.relative_to(ROOT)} is out of date: run scripts/licenses.py {args[0]} and commit it")
        return
    out.write_text(new, encoding="utf-8")
    data = json.loads(new)
    print(f"{out.relative_to(ROOT)}: {len(data['items'])} items, {len(data['texts'])} texts, {len(new.encode())} bytes")


main()
