# Distributing compiled programs

This page covers programs built by Ferropy. To install the compiler itself,
see [installation](installation.md).

## Executables and companion libraries

On Linux and macOS, distribute the executable. On Windows, fallback builds
also need companion DLLs because CPython cannot be linked statically.
`ferropy build` writes these beside the executable, wherever `-o` puts it.
For a program that targets Python 3.14:

```text
app.exe
python314.dll          CPython, for the release the program targets
python3.dll            the stable ABI, if a bundled extension module needs it
vcruntime140.dll       the C runtime CPython needs
vcruntime140_1.dll
```

The DLL's name follows the target release, such as `python311.dll` for
3.11 and `python314t.dll` for 3.14t. Copy the files together. Programs built
for the same release can share them. The build replaces files with the same
names, but never the input or the executable.

## Local paths

Release builds leave out the directories of the machine that built them. Panic
messages name `/cargo`, `/rust`, `/target` and `/build` in place of Cargo's
home, the Rust toolchain and the build directories. The modules of a Python
extension [run under their paths in the project](differences.md#paths-of-modules-in-python-extensions).
Two outputs keep local paths:

- `--debug` builds, and release builds that Cargo's configuration gives debug
  information, keep the paths for debuggers.
- The crate that `--lib` writes is compiled by your own Cargo build, whose
  settings decide.

## Bundled packages

A fallback binary bundles the installed packages the program imports, with
their metadata, licenses, package data and shared libraries. Compiled
extension modules run as in CPython, and win over Python source of the same
name, as mypyc builds ship. Since compiled code can import modules that no
source names, a package with extension modules comes with every module it
has and the packages those import. It also brings the packages that its
metadata requires on the target release and platform, and theirs while they
have extension modules. Requirements of an extra stay out unless another of
these packages asks for the extra. The build warns of a requirement that is
not installed.

The binary also has the metadata of the program's own project, such as its
version and entry points, which `importlib.metadata` reads. It comes from the
installed distribution that `project.name` in the nearest `pyproject.toml`
names. If the environment has none, the build warns where the program or a
bundled package imports `importlib.metadata`, its backport `importlib_metadata`
or `pkg_resources`. Install the project there first, for example with `uv sync`
or `pip install --editable .`.

The metadata of bundled packages omits the directories that they were installed
from or built in: `direct_url.json`, `.pth` files, `sboms/`, the URLs of local
requirements and the `RECORD` rows of files outside `site-packages` stay out.

[How a fallback build differs from CPython](differences.md) lists the
packages and modules a build rejects or leaves out, and how to bundle modules
that only `importlib` names.

## Program data

Installed packages use their `RECORD` file to select resources. For a local
packaged project, reuse an existing wheel's selection:

```sh
ferropy build --data-from-wheel dist/demo-1.0-py3-none-any.whl app.py
```

Ferropy reads the wheel's `RECORD` and maps non-Python resources to the
corresponding bundled module directories, including package entrypoints and
`src` layouts. If a mapping is ambiguous, leave out that wheel and include the
resources it holds with `--add-data`. Ferropy handles
`purelib` and `platlib` resource paths and preserves license files. Build the
wheel with the project's existing tooling; Ferropy does not interpret backend
include/exclude settings, install the wheel's Python code or compiled extension
modules, or resolve dependencies. It warns about each extension module it leaves
out that the program does not already bundle. Keep the wheel and the source tree
in sync. Files installed relative to `sys.prefix` need an explicit
program-relative mapping instead.

For scripts and extra assets, map files or directory contents explicitly:

```sh
ferropy build --add-data words.txt=. --add-data assets=localpkg/assets app.py
```

`SOURCE=DEST` reads the source relative to the working directory and copies it
into a directory relative to the entry module. The last `=` separates them, so a
source may contain `=` but a destination may not. Files keep their basenames;
directories copy their contents, including empty directories. Repeat either
flag to include more resources. Ferropy rejects symbolic links and destinations
that replace bundled code or other files.

Parent destinations, such as `--add-data pyproject.toml=../..`, preserve reads
through `Path(__file__).parents[2]`. Ferropy nests the program deeply enough to
keep every destination inside its private extraction directory. A fallback binary
embeds its resources and does not need the original source tree at runtime. A
program that compiles entirely to Rust reads no bundled files, so its build only
checks that the named sources and wheels are valid.

## Platform compatibility

A fallback program needs an OS compatible with its compiled code, embedded
CPython and bundled extension modules. On Linux, a wheel's manylinux tag names
the oldest glibc it needs, such as 2.28 for `manylinux_2_28`. On macOS, the
version in a wheel's tag, such as 14.0 for `macosx_14_0_arm64`, is the oldest
macOS it runs on. The binary needs at least the highest minimum version required by
its native code, CPython and bundled wheels. On Windows, a wheel that needs
the Visual C++ runtime without shipping it needs it installed, as under CPython.

The binary loads extension modules from its cache, so the cache must be on
a file system that allows running code. If the user cache directory is
mounted `noexec`, point the binary to another with `FERROPY_CACHE_DIR`.

See [cache and cleanup](usage.md#cache-and-cleanup) for the extracted layout.

## Licenses

Native builds include Ferropy's runtime. Its original code is available under
MIT or Apache-2.0, at your option; CPython-derived portions also retain Python's
license terms. The generated runtime and support crates carry license files and
a `NOTICE` in the [Cargo build cache](usage.md#cache-and-cleanup).

When distributing a program, include the applicable licenses and notices for
its runtime, Rust dependencies, bundled CPython and Python packages. Choosing
MIT for Ferropy does not replace third-party terms or set the license of your
own Python source.

## Signing

The bundled program lives in a section covered by the executable signature.
Ferropy ad-hoc signs macOS fallback executables after embedding their payload.
That signature does not establish a publisher identity. Ferropy does not yet
provide publisher-signing or notarization options; the output can be signed
after the build with the platform tools below.

For macOS Developer ID distribution, use your signing identity and submit the
signed program to [Apple's notarization service](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution).
These credentials and the notarization service are platform requirements;
automating their use is additional Ferropy integration work.

The hardened runtime normally loads libraries signed by Apple or the same team.
Loading extension modules signed by other teams or ad hoc requires the
[`com.apple.security.cs.disable-library-validation` entitlement](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.cs.disable-library-validation):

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

On Windows, Ferropy does not add an Authenticode signature. Use your own
code-signing certificate and private key through
[SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/using-signtool-to-sign-a-file)
or a signing service. Sign the executable and its DLLs:

```powershell
signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /a app.exe python314.dll
```
