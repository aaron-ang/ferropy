# Distributing compiled programs

This page covers shipping programs built by Ferropy. To install the compiler,
see [installation](installation.md).

## Executables and companion libraries

On Linux and macOS, distribute the single executable. On Windows, fallback
builds also need companion DLLs written beside the executable (wherever `-o`
places it). For a Python 3.14 target:

```text
app.exe
python314.dll          CPython for the target release (e.g. python311.dll, python314t.dll)
python3.dll            stable ABI, when a bundled extension needs it
vcruntime140.dll       C runtime required by CPython
vcruntime140_1.dll
```

Copy these files together. Programs targeting the same Python release can share
the DLLs.

## Local paths

Release builds remap Cargo, Rust toolchain, and build paths to `/cargo`,
`/rust`, `/target`, and `/build` so local machine directories do not leak into
binaries. `--debug` builds and `--lib` crates follow your Cargo configuration.

## Bundled packages

Fallback binaries bundle the installed packages your program imports—including
compiled extensions, package data, licenses, and distribution metadata—while
stripping local install paths (`direct_url.json`, `.pth` files). Packages with
compiled extensions bring their full module tree and required dependencies.

- If your program or a dependency reads `importlib.metadata` for your own
  project, install the project in the build environment first (for example,
  `uv sync` or `pip install -e .`).
- Dynamic imports (such as `importlib.import_module`) are not discovered
  statically; pass `--include <module>` to bundle them. See
  [known differences](differences.md#fallback-binaries-and-native-functions).

## Program data

In fallback binaries, bundle non-Python files from an existing wheel with:

```sh
ferropy build --data-from-wheel dist/demo-1.0-py3-none-any.whl app.py
```

Ferropy reads the wheel's `RECORD` and maps its non-Python data and license
files into the bundled module directories (it does not install Python code or
dependencies from the wheel).

For scripts or extra assets, pass `--add-data SOURCE=DEST` (repeatable):

```sh
ferropy build --add-data words.txt=. --add-data assets=localpkg/assets app.py
```

`SOURCE` is read relative to the working directory and copied into `DEST`
relative to the entry module (parent paths like `../..` are supported). If
`DEST` is in an installed package, each installed directory of the package gets a
copy, and Python modules go only there unless the program has `DEST` too.
Symlinks, destinations that overwrite or hide bundled files, and an `__init__.py`
for a package with several directories are rejected.

## Platform compatibility

A fallback binary requires an OS compatible with its native code, embedded
CPython, and bundled wheels (the highest minimum glibc/manylinux version on
Linux, macOS deployment target on macOS, or VC++ runtime on Windows).

Fallback binaries load extension modules from their extraction cache, so the
cache directory must allow execution. If the default cache is mounted `noexec`,
set `FERROPY_CACHE_DIR` to an executable filesystem. See
[cache and cleanup](usage.md#cache-and-cleanup).

## Licenses

Native builds include Ferropy's runtime (MIT or Apache-2.0; CPython-derived
parts retain Python's license). License files and `NOTICE` are written into the
Cargo build cache. When distributing a binary, include the applicable licenses
and notices for the runtime, Rust dependencies, bundled CPython, and bundled
Python packages.

## Signing

The bundled payload sits inside a section covered by the executable signature.
Ferropy ad-hoc signs macOS fallback executables automatically; for public
distribution, sign and notarize after building with platform tools.

**macOS (Developer ID + notarization):** Loading third-party or ad-hoc signed
extension modules under the hardened runtime requires the
[`com.apple.security.cs.disable-library-validation`](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.cs.disable-library-validation)
entitlement:

```bash
cat > entitlements.plist <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>com.apple.security.cs.disable-library-validation</key>
  <true/>
</dict>
</plist>
EOF
codesign --force --options runtime --timestamp --entitlements entitlements.plist \
  --sign "Developer ID Application: Your Name (TEAMID)" app
ditto -c -k --keepParent app app.zip
xcrun notarytool submit app.zip --keychain-profile "notary" --wait
```

**Windows (Authenticode):** Sign the executable and its companion DLLs with
[SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/using-signtool-to-sign-a-file):

```powershell
signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /a app.exe python314.dll
```
