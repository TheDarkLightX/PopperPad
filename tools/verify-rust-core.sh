#!/usr/bin/env bash
# Run on a trusted build host. Both tools and the fresh evidence directory
# are supplied by the caller. Nothing here can publish a PopperPad effect.
set -euo pipefail
if [[ $# != 3 || $2 != /* || $3 != /* ]]; then
  echo "usage: $0 synth|lean ABSOLUTE_EXECUTABLE ABSOLUTE_NEW_DIRECTORY" >&2
  exit 64
fi
root=$(cd "$(dirname "$0")/.." && pwd)
tool=$2
out=$3
core="$root/rust/popperpad-core"
mkdir "$out"
cd "$out"
case "$1" in
  synth)
    "$tool" --no-kb --version
    rustc --version
    for unit in service gate verdict; do
      contract="$core/contracts/$unit.json"
      "$tool" --no-kb synth run "$contract" --target rust --out "$unit" > "$unit.emit.json"
      cmp "$core/src/generated/$unit.rs" "$unit/transition.rs"
      "$tool" --no-kb synth run "$contract" --target rust --out "$unit" --check > "$unit.check.json"
      "$tool" --no-kb synth verify "$contract" --target rust --out "$unit" \
        --receipt "$unit.receipt.json" > "$unit.verify.json"
      echo "Checked $unit against the exact compiled source"
    done
    # A divergent source must be refused even if it still compiles.
    cp -R service tampered
    printf '\n// drift\n' >> tampered/transition.rs
    if "$tool" --no-kb synth run "$core/contracts/service.json" --target rust --out tampered --check > drift.json; then
      echo "accepted source drift" >&2
      exit 1
    else
      status=$?
      [[ $status == 1 ]] && grep -iq 'drift' drift.json || { cat drift.json >&2; exit 1; }
    fi
    ;;
  lean)
    export LEAN_PATH="$out" LEAN_NUM_THREADS=1
    "$tool" --version
    cp "$root/formal/PeerGrant.lean" "$root/formal/KernelProjection.lean" .
    for name in PeerGrant KernelProjection; do
      "$tool" -j1 -DwarningAsError=true -o "$name.olean" "$name.lean"
    done
    cargo run --quiet --manifest-path "$core/Cargo.toml" --example verified_rows > observed.txt
    # The executable can supply only digits and separators. It cannot choose
    # a theorem, weaken a domain, or inject Lean syntax into the check.
    echo 'import KernelProjection' > Replay.lean
    {
      for name in service gate verdict; do
        IFS= read -r row
        [[ $row =~ ^\[[0-3](,\ [0-3])*\]$ ]] || { echo "invalid row" >&2; exit 1; }
        printf 'example : KernelProjection.%sRows = %s := by decide +kernel\n' "$name" "$row" >> Replay.lean
      done
      if IFS= read -r extra || [[ -n $extra ]]; then echo "extra observations" >&2; exit 1; fi
    } < observed.txt
    "$tool" -j1 -DwarningAsError=true Replay.lean
    echo 'Lean checked 64 service, 48 gate and 16 verdict outputs'
    # Flip the first service refusal to a charge. Fail if the altered table survives.
    sed 's/serviceRows = \[0,/serviceRows = [2,/' Replay.lean > Wrong.lean
    if cmp -s Replay.lean Wrong.lean || "$tool" -j1 Wrong.lean > wrong.log 2>&1; then
      echo "missing or undetected charge mutation" >&2
      exit 1
    fi
    grep -q 'error:.*decide' wrong.log || { cat wrong.log >&2; exit 1; }
    ;;
  *)
    echo 'expected synth or lean' >&2
    exit 64
    ;;
esac
