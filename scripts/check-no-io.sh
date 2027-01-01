#!/usr/bin/env bash
# ADR 004: the core and the lsp crate do no I/O.
# Fails if one of them depends on a crate that is not in the list below, or uses a part of the
# standard library that does I/O or reads the real time.
set -euo pipefail
cd "$(dirname "$0")/.."

# Crates without I/O. Add a crate only after you make sure that it does no I/O.
allowed='itoa|lsp-switch-core|lsp-switch-lsp|memchr|proc-macro2|quote|ryu|serde|serde_core|serde_derive|serde_json|syn|thiserror|thiserror-impl|unicode-ident|zmij'
forbidden='std::(env|fs|io|net|os|process|thread)\b|std::\{|Instant::now|SystemTime::now'
status=0

for crate in core lsp; do
    dependencies=$(cargo tree --locked -p "lsp-switch-$crate" -e normal,build --prefix none --format '{p}' | awk '{print $1}' | sort -u)
    if unknown=$(grep -vxE "$allowed" <<<"$dependencies"); then
        echo "crates/$crate depends on crates that are not in the list: ${unknown//$'\n'/, }" >&2
        status=1
    fi
    if grep -rnE "$forbidden" "crates/$crate/src"; then
        echo "crates/$crate must not do I/O (see the lines above)" >&2
        status=1
    fi
done

exit $status
