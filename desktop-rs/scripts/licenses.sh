#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Writes the list the page "Open-source licenses" shows: what the app is linked with on Windows and Linux, and what it
# took over from others. Run it after a change of dependencies. `--check` only says whether that was forgotten.
set -euo pipefail
cd "$(dirname "$0")/.."
list=crates/shell/data/licenses.txt
make() {
    # Name, version, licence and address, with tabs between them.
    printf '%s\t%s\t%s\t%s\n' \
        "ANGLE" 2.1.27548 BSD-3-Clause https://github.com/AvaloniaUI/angle \
        "Backdrop (liquid glass shaders)" 2.0.1 Apache-2.0 https://github.com/Kyant0/AndroidLiquidGlass \
        "BitChord (YouTube Music client)" 1.9.1 GPL-3.0 https://github.com/kushagrasinghx/BitChord \
        "Compose animation core" 1.12 Apache-2.0 https://github.com/JetBrains/compose-multiplatform-core \
        "ICU data" "" Unicode-3.0 https://github.com/unicode-org/icu \
        "InnerTubeX" 0.12.0 GPL-3.0 https://github.com/MetrolistGroup/innertubex \
        "Inter" "" OFL-1.1 https://github.com/rsms/inter \
        "libopus" "" BSD-3-Clause https://opus-codec.org \
        "Material icons" "" Apache-2.0 https://github.com/google/material-design-icons \
        "Skia" m150 BSD-3-Clause https://skia.org \
        "SQLite" "" "Public domain" https://sqlite.org \
        "Time zone database" "" "Public domain" https://www.iana.org/time-zones \
        "VLC (equalizer)" 3.0 LGPL-2.1-or-later https://www.videolan.org/vlc
    for target in x86_64-pc-windows-msvc x86_64-unknown-linux-gnu; do
        cargo tree --locked --package blossom --edges normal,no-proc-macro --target "$target" --prefix none --format '{p}|{l}|{r}'
    done | grep -v "($PWD" | sed -E 's/ \(\*\)//; s/^([^ ]+) v([^|]+)\|([^|]*)\|(.*)$/\1\t\2\t\3\t\4/'
}
if [[ ${1-} == --check ]]; then
    diff -u "$list" <(make | LC_ALL=C sort -fu) || { echo "run scripts/licenses.sh" >&2; exit 1; }
else
    mkdir -p "$(dirname "$list")"
    make | LC_ALL=C sort -fu > "$list.new"
    mv "$list.new" "$list"
fi
