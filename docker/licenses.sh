#!/usr/bin/env bash
# Name, version, licence and source of everything the image ships beside the mixer, and the licence
# texts. docker/Dockerfile runs one part per stage, because each stage has other sources:
#   licenses.sh mxl <dir>    stage mxl: libmxl and what is linked into it
#   licenses.sh web <dir>    stage web: the npm packages in the bundled page
#   licenses.sh rust <dir>   stage build: the crates in the binaries, the libraries and models in them
#   licenses.sh all <dir>    stage runtime: the Ubuntu packages, and the parts put together
# The result is /usr/share/doc/mxl-audio-mixer/THIRD_PARTY_LICENSES.md with the texts in licenses/
# beside it. The copy in the repository is the one of the last build (docs/development.md).
# shellcheck disable=SC2012,SC2015,SC2016
set -euo pipefail
export LC_ALL=C

part=$1
out=$2
mkdir -p "$out/licenses"

# row <directory> <name> <version> <licence> <source> <text files...>
row() {
    local dir=$1 name=$2 version=$3 licence=$4 source=$5
    shift 5
    if [ -z "$version" ] || [ $# = 0 ]; then
        echo "licenses.sh: no version or no licence text of $name" >&2
        exit 1
    fi
    mkdir -p "$out/licenses/$dir"
    cp "$@" "$out/licenses/$dir/"
    echo "| $name | $version | $licence | $source | \`licenses/$dir\` |" >>"$out/$part.md"
}
heading() {
    printf '\n## %s\n\n| Name | Version | Licence | Source | Texts |\n| --- | --- | --- | --- | --- |\n' "$1" >>"$out/$part.md"
}
# The licence files in a source directory.
texts() { find "$1" -maxdepth 1 -type f -regextype posix-extended -iregex '.*/(un)?(licen[cs]e|copying|copyright|notice)[^/]*' | sort; }

case $part in
mxl)
    src=${MXL_BUILD_DIR:-/tmp/mxl}
    share=$src/build/vcpkg_installed/x64-linux/share
    port() { sed -n '/"versionInfo"/{s/.*: "\(.*\)".*/\1/p;q}' "$share/$1/vcpkg.spdx.json"; }
    heading "libmxl"
    row mxl "MXL (shared library, and the Rust bindings in the binaries)" "$(git -C "$src/src" rev-parse HEAD)" Apache-2.0 https://github.com/dmf-mxl/mxl "$src/src/LICENSE.txt"
    row fmt "fmt (in libmxl)" "$(port fmt)" MIT https://github.com/fmtlib/fmt "$share/fmt/copyright"
    row spdlog "spdlog (in libmxl)" "$(port spdlog)" MIT https://github.com/gabime/spdlog "$share/spdlog/copyright"
    row stduuid "stduuid (in libmxl)" "$(port stduuid)" MIT https://github.com/mariusbancila/stduuid "$share/stduuid/copyright"
    row ms-gsl "Microsoft GSL (in libmxl)" "$(port ms-gsl)" MIT https://github.com/microsoft/GSL "$share/ms-gsl/copyright"
    row libuuid "libuuid (in libmxl)" "$(port libuuid)" BSD-3-Clause https://sourceforge.net/projects/libuuid/ "$share/libuuid/copyright"
    row picojson "picojson (in libmxl)" "$(port picojson)" BSD-2-Clause https://github.com/kazuho/picojson "$share/picojson/copyright"
    ;;
web)
    heading "Web page (embedded in the binary)"
    # What vite bundles: the runtime of Vue, Vue Flow, and what Vue Flow has inside its own files.
    for name in vue @vue/reactivity @vue/runtime-core @vue/runtime-dom @vue/shared \
        @vue-flow/core @vue-flow/controls @vue-flow/minimap @vueuse/core @vueuse/shared \
        d3-color d3-dispatch d3-drag d3-ease d3-interpolate d3-selection d3-timer d3-transition d3-zoom; do
        dir=node_modules/$name
        mapfile -t files < <(texts "$dir")
        field() { node -p "const p = require('./$dir/package.json'); $1"; }
        row "npm-${name//[@\/]/_}" "$name" "$(field p.version)" "$(field p.license)" \
            "$(field "(p.repository.url || p.repository).replace(/^git\\+/, '').replace(/\\.git$/, '')")" "${files[@]}"
    done
    ;;
rust)
    heading "In the binaries"
    row opus "libopus (built by opusic-sys)" "as in opusic-sys" BSD-3-Clause https://opus-codec.org "$(ls -d "$CARGO_HOME"/registry/src/*/opusic-sys-*/opus | head -1)/COPYING"
    row onnxruntime "ONNX Runtime (prebuilt, linked by ort; its own parts are in its notices)" "$(grep -rhom1 'ms@[0-9.]*' "$CARGO_HOME"/registry/src/*/ort-sys-*/build | head -1 | cut -d@ -f2)" MIT https://github.com/microsoft/onnxruntime \
        assets/onnxruntime.LICENSE assets/onnxruntime.ThirdPartyNotices.txt
    row silero-vad "Silero VAD (model)" "file sha256 $(sha256sum assets/silero_vad.onnx | cut -c1-12)" MIT https://github.com/snakers4/silero-vad assets/silero_vad.LICENSE
    row com-is-assist "Com-IS-Assist (control core, ported)" "$(sed -n 's/.*commit \([0-9a-f]\{7,\}\).*/\1/p' src/auto/comis/mod.rs | head -1)" MIT "Andreas Weiss" src/auto/comis/LICENSE
    doc=$(rustc --print sysroot)/share/doc/rust
    row rust-std "Rust standard library" "$(rustc --version | cut -d' ' -f2)" "MIT OR Apache-2.0" https://github.com/rust-lang/rust "$doc/COPYRIGHT-library.html" "$doc"/licenses/{MIT,Apache-2.0}.txt
    heading "Rust crates"
    # cargo tree without build scripts, test crates and procedural macros: what is linked.
    crates=$(cargo tree --locked -e normal,no-proc-macro --prefix none -f '{p}|{l}|{r}' |
        sed -E 's/^([^ ]+) v([^ |]+)[^|]*\|/\1|\2|/; s/ \(\*\)$//' | sort -u)
    while IFS='|' read -r name version licence source; do
        # The bindings of MXL: the row of MXL above.
        case $name in mxl | mxl-sys | mxl-audio-mixer) continue ;; esac
        dir=$(ls -d "$CARGO_HOME"/registry/src/*/"$name-$version" "$CARGO_HOME"/git/checkouts/"$name"-*/* 2>/dev/null | head -1 || true)
        mapfile -t files < <(texts "$dir")
        row "crate-$name-$version" "$name" "$version" "$licence" "$source" "${files[@]}"
    done <<<"$crates"
    ;;
all)
    list=$out/THIRD_PARTY_LICENSES.md
    cat >"$list" <<'TEXT'
# Third-party software in the image

Written by `docker/licenses.sh` during the image build. The source code of the mixer is MIT (`LICENSE`).
The image label also names the licences of what is linked into the mixer (MPL-2.0 is Eigen in ONNX Runtime)
or added beside it. The Ubuntu base image has its own licences, among them the GPL for separate programs such
as bash; the last table lists them. The mixer is not linked with a GPL library. In the image
this file is `/usr/share/doc/mxl-audio-mixer/THIRD_PARTY_LICENSES.md`; the texts are in `licenses/` beside it.
TEXT
    cat "$out/mxl.md" "$out/rust.md" "$out/web.md" >>"$list"
    rm "$out/mxl.md" "$out/rust.md" "$out/web.md"
    {
        printf '\n## MediaMTX (a separate program)\n\n'
        printf 'MediaMTX %s, MIT, https://github.com/bluenviron/mediamtx, text in `/usr/share/doc/mediamtx/LICENSE`. The Go modules in it are named in its `go.mod`.\n' "$MEDIAMTX_VERSION"
        printf '\n## Ubuntu packages\n\nThe texts are in `/usr/share/doc/<package>/copyright`, the sources on https://packages.ubuntu.com.\n\n'
        printf '| Package | Version | Source package | Licences named in its copyright file |\n| --- | --- | --- | --- |\n'
        dpkg-query -W -f '${Package}\t${Version}\t${source:Package}\n' | sort | while IFS=$'\t' read -r name version source; do
            file=/usr/share/doc/$name/copyright
            names=$([ -e "$file" ] && sed -n 's/^License: *\([^ ].*\)$/\1/p' "$file" | tr -d '|' | sort -u | paste -sd ';' | sed 's/;/; /g' || true)
            printf '| %s | %s | %s | %s |\n' "$name" "$version" "$source" "${names:-see the file}"
        done
    } >>"$list"
    chmod -R a+rX "$out"
    ;;
esac
