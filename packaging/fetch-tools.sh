#!/usr/bin/env bash
# Fetch pinned BLAST+ binaries and build deacon into packaging/vendor/bin.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
vendor="$here/vendor"
bin="$vendor/bin"
mkdir -p "$bin" "$vendor/dl"

blast_ver="$(grep -A1 '^\[blast\]' "$here/tools.toml" | sed -n 's/^version = "\(.*\)"/\1/p')"
deacon_ver="$(grep -A1 '^\[deacon\]' "$here/tools.toml" | sed -n 's/^version = "\(.*\)"/\1/p')"
target_cpu="$(sed -n 's/^target_cpu = "\(.*\)"/\1/p' "$here/tools.toml")"

tarball="ncbi-blast-${blast_ver}+-x64-linux.tar.gz"
base="https://ftp.ncbi.nlm.nih.gov/blast/executables/blast+/${blast_ver}"
if [[ ! -x "$bin/blastn" ]]; then
  echo "==> BLAST+ ${blast_ver}"
  (cd "$vendor/dl" && curl -fSLO -C - "$base/$tarball" && curl -fsSLO "$base/$tarball.md5" && md5sum -c "$tarball.md5")
  tar -xzf "$vendor/dl/$tarball" -C "$vendor/dl"
  for b in blastn blastdbcmd makeblastdb; do
    install -m 0755 "$vendor/dl/ncbi-blast-${blast_ver}+/bin/$b" "$bin/$b"
  done
fi

if [[ ! -x "$bin/deacon" ]]; then
  echo "==> deacon ${deacon_ver} (target-cpu=${target_cpu})"
  RUSTFLAGS="-C target-cpu=${target_cpu}" cargo install --locked deacon --version "$deacon_ver" --root "$vendor/deacon-build"
  install -m 0755 "$vendor/deacon-build/bin/deacon" "$bin/deacon"
fi

"$bin/blastn" -version | head -1
"$bin/deacon" --version
