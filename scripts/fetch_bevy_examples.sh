#!/usr/bin/env bash
# Fetch Bevy showcase games and prepare them as fixtures for bevy_playtest.
#
# FEATURE-GATED TRANSFORM (self-dev-dependency pattern): each fixture
# is upstream source with two cfg-gated mechanical edits (game_menu adds
# a third wiring edit for its committed synthetic journey extension):
#   1) `DefaultPlugins` rewritten to a call to `default_plugins()` —
#      a helper pair that returns bevy_playtest::PlaytestDefaultPlugins
#      under the `playtest` feature (drops WinitPlugin when a playtest
#      env var is set; bevy_winit 0.20 builds its event loop EAGERLY at
#      plugin-build time) and plain DefaultPlugins otherwise.
#   2) `.add_plugins(playtest_plugins())` inserted before the final
#      `.run()` — an empty tuple without the feature, the PlaytestPlugin
#      with it.
#
# Plus a Cargo.toml with an optional bevy_playtest dep, a `playtest`
# feature, and a SELF-dev-dependency that activates the feature only
# for test builds — so:
#   - plain `cargo build` / `--release`: ZERO bevy_playtest code
#   - plain `cargo test`: feature on, runs tests/playtest.rs (the
#     battery), the exact user-facing integration pattern
#
# No lib.rs, no build_app(), no wrapper module, no fixture-runner.
#
# Run from the bevy_playtest repo root.

set -euo pipefail

die() { echo "ERROR: $*" >&2; exit 1; }

# Bevy version pin: Cargo.lock is the single source of truth for the
# version. Renovate bumps the harness's bevy_* deps (and the lockfiles)
# — reading the locked version here means a dependency bump
# automatically picks up the matching showcase sources. Previously the
# rev was hardcoded and drifted silently whenever renovate bumped
# Cargo.toml without the .sh.
#
# The matching upstream tag is resolved to its commit at fetch time via
# `git ls-remote`; all raw fetches then use that commit SHA rather than
# the tag ref, so one run cannot mix files from a repointed tag. The
# resolved revision is logged. This is a version pin, not an
# independently pinned upstream commit: a force-updated tag could change
# the fetched fixtures on a later run.
BEVY_VERSION="$(sed -n '/^name = "bevy_app"$/{n;p;}' Cargo.lock | sed 's/^version = "\(.*\)"$/\1/')"
[ -n "$BEVY_VERSION" ] || die "could not read bevy_app version from Cargo.lock"
BEVY_TAG="v${BEVY_VERSION}"
BEVY_REV="$(git ls-remote https://github.com/bevyengine/bevy "refs/tags/${BEVY_TAG}" | awk '{print $1}')"
[ -n "$BEVY_REV" ] || die "no tag ${BEVY_TAG} on bevyengine/bevy (Cargo.lock and upstream out of sync?)"
echo "Bevy pin: ${BEVY_TAG} -> ${BEVY_REV}"
FIXTURES_DIR="fixtures"
# Local Bevy checkout override — OPT-IN. The default is always the
# GitHub fetch at the revision resolved above; a local checkout at a
# different rev would silently produce different fixtures than CI.
# Set BEVY_PLAYTEST_USE_LOCAL_BEVY=1 (and optionally LOCAL_BEVY=path).
USE_LOCAL_BEVY="${BEVY_PLAYTEST_USE_LOCAL_BEVY:-0}"
LOCAL_BEVY="${LOCAL_BEVY:-$HOME/src/github.com/bevyengine/bevy}"

echo "Fetching Bevy ${BEVY_REV} showcase games..."

# The fixture set. Enumerated explicitly (not globbed from a local
# checkout) so the script works identically on CI, where no Bevy repo
# exists. Keep in sync with the broad fixture battery in .github/workflows/scheduled.yml.
SHOWCASE_GAMES=(
    alien_cake_addict
    breakout
    contributors
    desk_toy
    game_menu
    loading_screen
    mines
)

# Fetch Bevy's dev-dependencies once (for CI fallback). Version-suffixed
# so a Cargo.lock bump invalidates the cache instead of silently
# reusing the previous revision's dev-dependency lines.
CACHE_TOML="${FIXTURES_DIR}/.bevy-cargo-toml-${BEVY_VERSION}"
if [ ! -f "$CACHE_TOML" ]; then
    mkdir -p "${FIXTURES_DIR}"
    curl -sfL --retry 3 --retry-delay 2 \
        "https://raw.githubusercontent.com/bevyengine/bevy/${BEVY_REV}/Cargo.toml" \
        -o "$CACHE_TOML"
fi

dev_dep_line() {
    sed -n '/^\[dev-dependencies\]/,/^\[/p' "$CACHE_TOML" \
        | grep -E "^${1} ?=" | head -1
}

fixture_extra_deps() {
    local src="$1"
    grep -oE '(^|[ ,(.])[a-z0-9_]+::' "$src" | sed 's/[ ,(.]//; s/::$//' \
        | grep -v -e '^std$' -e '^bevy$' -e '^core$' -e '^alloc$' \
                  -e '^pipelines_ready$' -e '^stepping$' -e '^super$' -e '^crate$' -e '^self$' \
        | sort -u \
        | while read -r crate; do
            line=$(dev_dep_line "$crate")
            [ -n "$line" ] && echo "$line"
        done
}

for name in "${SHOWCASE_GAMES[@]}"; do
    rel="examples/showcase/${name}.rs"
    target_dir="${FIXTURES_DIR}/${name}"

    echo "Processing: $name"
    mkdir -p "${target_dir}/src"

    # 1. Fetch pristine upstream source + sibling modules
    fetch_raw() { # $1 = repo-relative path, $2 = dest
        if [ "${USE_LOCAL_BEVY}" = "1" ] && [ -f "${LOCAL_BEVY}/${1}" ]; then
            cp "${LOCAL_BEVY}/${1}" "$2"
        else
            # Percent-encode the path: raw.githubusercontent.com rejects
            # unencoded spaces (e.g. "textures/Game Icons/right.png").
            url_path=$(python3 -c 'import urllib.parse, sys; print(urllib.parse.quote(sys.argv[1]))' "$1")
            curl -sfL --retry 3 --retry-delay 2 \
                "https://raw.githubusercontent.com/bevyengine/bevy/${BEVY_REV}/${url_path}" -o "$2"
        fi
    }
    fetch_raw "${rel}" "${target_dir}/src/main.rs"
    # Copy sibling module files referenced by `mod X;` declarations
    while read -r modname; do
        if fetch_raw "examples/showcase/${modname}.rs" "${target_dir}/src/${modname}.rs" 2>/dev/null; then
            echo "    (also copying ${modname}.rs)"
        else
            rm -f "${target_dir}/src/${modname}.rs"
        fi
    done < <(sed -n 's/^mod \([a-z_]*\);/\1/p' "${target_dir}/src/main.rs")
    echo "    (source: local checkout or github)"

    # 2. Feature-gated transform (self-dev-dependency pattern):
    #    a) `DefaultPlugins` -> `default_plugins()` call + cfg'd helper
    #       pair returning PlaytestDefaultPlugins (playtest) / plain
    #       DefaultPlugins (otherwise).
    #    b) `.add_plugins(playtest_plugins())` before `.run()` — cfg'd
    #       helper returning the PlaytestPlugin (playtest) / empty
    #       tuple (otherwise).
    #    Without the feature, plain `cargo build` compiles the ORIGINAL
    #    plugin graph unchanged; only `cargo test` (via the self-dev-dep)
    #    activates the feature. Games that construct DefaultPlugins
    #    differently will die loudly here — never silently ship a
    #    windowed fixture.
    python3 - "${target_dir}/src/main.rs" "${target_dir}/src/main.rs" << 'PYEOF'
import re, sys
path = sys.argv[1]
src = open(path).read()
# Step a: alias DefaultPlugins via a cfg'd helper fn (rustfmt-stable:
# no import alias pair fighting alphabetical sort). Keeps `.set(...)`
# modifier chains intact — the call yields the group, `.set()` on the
# returned group works identically.
helper = '''#[cfg(feature = "playtest")]
fn default_plugins() -> bevy_playtest::PlaytestDefaultPlugins {
    bevy_playtest::PlaytestDefaultPlugins
}
#[cfg(not(feature = "playtest"))]
fn default_plugins() -> bevy::DefaultPlugins {
    bevy::DefaultPlugins
}
'''
# Rewrite the single DefaultPlugins reference to default_plugins().
out, n = re.subn(
    r"(?<![A-Za-z_:.])DefaultPlugins(?!\()",
    "default_plugins()",
    src,
)
if n != 1:
    sys.exit(f"DefaultPlugins appears {n} times (need exactly 1)")
# Place the helper just before `fn main`.
if "fn default_plugins()" in out:
    sys.exit("default_plugins helper already present")
out = out.replace("fn main()", helper + "\nfn main()", 1)
# Step b: anchor to single `.run();` line; insert cfg'd PlaytestPlugin
# before it. `#[cfg]` cannot be attached to an expression inside a
# builder chain, so gate the *name*: `playtest_plugins()` resolves to
# a tuple of plugins, empty without the feature.
helper = '''#[cfg(feature = "playtest")]
fn playtest_plugins() -> (bevy_playtest::PlaytestPlugin,) {
    (bevy_playtest::PlaytestPlugin,)
}
#[cfg(not(feature = "playtest"))]
fn playtest_plugins() -> () {}
'''
# Place the helper just before `fn main`.
if "fn playtest_plugins()" in out:
    sys.exit("playtest_plugins helper already present")
out = out.replace("fn main()", helper + "\nfn main()", 1)
pat = re.compile(r"^([ \t]*)\.run\(\);$", re.M)
matches = pat.findall(out)
if len(matches) != 1:
    sys.exit(f"anchor '.run();' appears {len(matches)} times (need exactly 1)")
indent = matches[0] or "    "
plugin_line = f"{indent}.add_plugins(playtest_plugins())\n"
out, n = pat.subn(lambda m: plugin_line + m.group(0), out, count=1)
assert n == 1
open(path, "w").write(out)
PYEOF

    # Loud verification: both transformations MUST have landed exactly once.
    [ "$(grep -c 'add_plugins(playtest_plugins())' "${target_dir}/src/main.rs")" = "1" ] \
        || die "fixture ${name}: plugin insertion did not apply exactly once"
    [ "$(grep -c 'fn playtest_plugins()' "${target_dir}/src/main.rs")" = "2" ] \
        || die "fixture ${name}: playtest_plugins helper cfg pair incomplete (want 2 definitions)"
    grep -q 'bevy_playtest::PlaytestDefaultPlugins' "${target_dir}/src/main.rs" \
        || die "fixture ${name}: PlaytestDefaultPlugins swap did not apply"
    grep -q 'WinitPlugin' "${target_dir}/src/main.rs" \
        && die "fixture ${name}: raw WinitPlugin reference remains in patched main"

    # Synthetic journey extension (game_menu only): the committed source
    # lives at fixtures/game_menu/src/journey_extension.rs and is preserved
    # by regeneration. Wire the module and plugin into the generated main.
    if [ "$name" = "game_menu" ]; then
        [ -f "${target_dir}/src/journey_extension.rs" ] \
            || die "game_menu: committed journey_extension.rs is missing"
        python3 - "${target_dir}/src/main.rs" << 'PYEOF'
import sys
path = sys.argv[1]
src = open(path).read()
if "mod journey_extension;" in src:
    sys.exit("journey_extension module already present")
src = src.replace("use bevy::prelude::*;", "use bevy::prelude::*;\n\nmod journey_extension;", 1)
# Insert the plugin registration into the builder chain, right before the
# playtest plugin insertion.
anchor = ".add_plugins(playtest_plugins())"
if anchor not in src:
    sys.exit("journey_extension patch: playtest plugin anchor missing")
src = src.replace(
    anchor,
    ".add_plugins(journey_extension::plugin)\n        " + anchor,
    1,
)
open(path, "w").write(src)
PYEOF
        grep -q 'mod journey_extension;' "${target_dir}/src/main.rs" \
            || die "game_menu: journey extension module not wired"
        grep -q 'journey_extension::plugin' "${target_dir}/src/main.rs" \
            || die "game_menu: journey extension plugin not wired"
    fi

    # Standalone-crate fixups for sibling modules
    for f in "${target_dir}/src/"*.rs; do
        sed 's/bevy_ecs::/bevy::ecs::/g' "$f" > "$f.tmp" && mv "$f.tmp" "$f"
    done

    # 2b. Collect referenced assets (generic scan): every string the
    #     game loads at runtime must exist under the fixture's assets/
    #     dir or bevy_asset logs ERROR Path-not-found in CI. Scan:
    #     - direct literals in `.load("...")`
    #     - `&str` consts referenced by `.load(CONST)`
    #     - `.from_asset("...")` for .glb AND .gltf scenes. A .gltf
    #       is JSON that references sibling files ("uri" entries:
    #       .bin buffers, textures); the fetch loop below parses each
    #       fetched .gltf and pulls its dependencies too, so a .gltf
    #       is no longer "tolerated missing" — a bot pressing
    #       the level that loads it must not rack up log_error
    #       findings for assets the fixture simply failed to fetch.
    python3 - "${target_dir}/src" > "${target_dir}/.assets.list" << 'PYEOF'
import re, sys, pathlib

consts = {}
loads = set()
for f in pathlib.Path(sys.argv[1]).glob("*.rs"):
    src = f.read_text()
    # &str consts usable as .load(CONST)
    for name, val in re.findall(r'const\s+(\w+)\s*:\s*&str\s*=\s*"([^"]+)"', src):
        consts[name] = val
    # .load(<arg>) up to the matching close paren on the same call
    for m in re.finditer(r'\.load\(([^)]*)\)', src):
        arg = m.group(1).strip()
        lit = re.match(r'^"([^"]+)"$', arg)
        if lit:
            loads.add(lit.group(1))
        elif arg in consts:
            loads.add(consts[arg])
    # glb/gltf scenes from GltfAssetLabel::...().from_asset("...")
    for m in re.finditer(r'from_asset\("([^"]+\.(?:glb|gltf))"\)', src):
        loads.add(m.group(1))

for p in sorted(loads):
    print(p)
PYEOF

    # Fetch each referenced asset from the Bevy repo's assets/ root.
    # A fetched .gltf is parsed for "uri" references (buffers,
    # textures — relative to the .gltf's own directory) and each one
    # is fetched as well: a .gltf without its siblings is still a
    # broken load.
    fetch_gltf_deps() { # $1 = fetched .gltf path, $2 = repo-relative gltf dir
        python3 - "$1" "$2" << 'PYDEPS' | while read -r dep; do
import json, sys, pathlib
try:
    doc = json.loads(pathlib.Path(sys.argv[1]).read_text())
except (json.JSONDecodeError, OSError):
    sys.exit(0)  # tolerate: fetch_raw already warned
uris = []
for buffer in doc.get("buffers", []) or []:
    if "uri" in buffer:
        uris.append(buffer["uri"])
for image in doc.get("images", []) or []:
    if isinstance(image, dict) and "uri" in image:
        uris.append(image["uri"])
for uri in uris:
    if isinstance(uri, str) and uri and not uri.startswith("data:"):
        print(uri)
PYDEPS
            [ -n "$dep" ] || continue
            dest_rel="${2%/}/${dep}"
            dest="${target_dir}/assets/${dest_rel}"
            mkdir -p "$(dirname "$dest")"
            if fetch_raw "assets/${dest_rel}" "$dest"; then
                echo "    (gltf dep: ${dest_rel})"
            else
                echo "    WARNING: gltf dependency ${dest_rel} not found at pinned Bevy rev; skipping"
                rm -f "$dest"
            fi
        done
    }
    while read -r asset; do
        [ -n "$asset" ] || continue
        dest="${target_dir}/assets/${asset}"
        mkdir -p "$(dirname "$dest")"
        if fetch_raw "assets/${asset}" "$dest"; then
            echo "    (asset: ${asset})"
            case "$asset" in
                *.gltf) fetch_gltf_deps "$dest" "$(dirname "$asset")" ;;
            esac
        else
            echo "    WARNING: asset ${asset} not found at pinned Bevy rev; skipping"
            rm -f "$dest"
        fi
    done < "${target_dir}/.assets.list"
    rm -f "${target_dir}/.assets.list"

    # 3. Cargo.toml (workspace member later) — feature-gated
    #    self-dev-dependency pattern: plain `cargo build` compiles the
    #    game WITHOUT bevy_playtest; plain `cargo test` activates the
    #    `playtest` feature (via the self-dev-dep) and runs the
    #    battery from tests/playtest.rs.
    EXTRA_FEATURES=""
    if [ "$name" = "game_menu" ]; then
        EXTRA_FEATURES='journey_actor = []
journey_nomove = []
journey_error = []'
    fi
    cat > "${target_dir}/Cargo.toml" << EOF
# Auto-generated by scripts/fetch_bevy_examples.sh — do not edit by hand.
[package]
name = "fixture_${name//-/_}"
version = "0.1.0"
edition = "2024"
publish = false

[lints.rust]
# Upstream showcase code pokes these cfgs; expected, not an error.
unexpected_cfgs = { level = "allow" }

[features]
playtest = [
    "dep:bevy_playtest",
    "bevy_playtest/takeover",
    "bevy_playtest/render",
]
${EXTRA_FEATURES}

[dependencies]
bevy = { version = "0.20.0" }
bevy_playtest = { path = "../..", optional = true }
$(fixture_extra_deps "${target_dir}/src/main.rs")

[dev-dependencies]
# Self-dependency: activates OUR OWN \`playtest\` feature only for
# test/example/bench builds. Normal & release builds stay clean.
fixture_${name//-/_} = { path = ".", features = ["playtest"] }
EOF

    # 4. tests/playtest.rs — the per-game playtest assertions. This
    #    file is COMMITTED (hand-editable): regeneration seeds it only
    #    if missing, never overwrites, so per-game expectations (known
    #    findings, TODOs) survive upstream refreshes. Scenario
    #    selection lives HERE (Rust), not in env vars: the battery
    #    helper forwards BEVY_PLAYTEST_SCENARIO to the spawned game
    #    binary and isolates it from leaked shell vars.
    mkdir -p "${target_dir}/tests"
    if [[ ! -e "${target_dir}/tests/playtest.rs" ]]; then
    cat > "${target_dir}/tests/playtest.rs" << 'EOF'
//! Seeded by scripts/fetch_bevy_examples.sh — COMMITTED, edit freely.
//! Plain `cargo test` runs the default playtest battery against the
//! game binary (compiled with the playtest feature via the
//! self-dev-dependency). Per-game assertions belong here.
#[cfg(feature = "playtest")]
#[test]
fn playtest_battery() {
    bevy_playtest::battery::run_and_expect_clean(
        env!("CARGO_BIN_EXE_fixture_NAME"),
        bevy_playtest::battery::BUILTIN_BATTERY,
    );
}

// `cargo package` strips `[dev-dependencies]`, so the self-dev-dependency
// that auto-activates `playtest` is gone in an unpacked archive. Rather
// than fail to compile (missing `bevy_playtest`) or silently run zero
// playtests, surface it as an ignored test pointing at the fix.
#[cfg(not(feature = "playtest"))]
#[test]
#[ignore = "playtest feature inactive: self-dev-dependency stripped (e.g. cargo package). Run `cargo test --features playtest`."]
fn playtest_battery() {}
EOF
    # Substitute the fixture name portably (GNU sed treats `sed -i ''`
    # as a filename; python3 is available on macOS and Linux runners).
    python3 - "$name" "${target_dir}/tests/playtest.rs" << 'PYEOF'
import sys
name, path = sys.argv[1], sys.argv[2]
with open(path) as f:
    s = f.read()
with open(path, "w") as f:
    f.write(s.replace("fixture_NAME", "fixture_" + name.replace("-", "_")))
PYEOF
    fi

    # 5. README
    cat > "${target_dir}/README.md" << 'EOF'
# Fixture: NAME

## Zero-Contract Claim

- **src/main.rs** — upstream + TWO mechanical edits (both feature-gated
  via cfg'd helper pairs):
  1. `DefaultPlugins` rewritten to `default_plugins()` — returns
     `bevy_playtest::PlaytestDefaultPlugins` under the feature
     (headless-safe: drops `WinitPlugin` when a playtest env var is
     set), plain `bevy::DefaultPlugins` otherwise.
  2. `.add_plugins(playtest_plugins())` inserted before the final
     `.run()` — the PlaytestPlugin under the feature, an empty tuple
     otherwise.
- **tests/playtest.rs** — one generated test running the battery.
- **Cargo.toml** — optional `bevy_playtest` dep + `playtest` feature +
  self-dev-dependency (activates the feature only for test builds).

Plain `cargo build` / `cargo build --release` compile the game WITHOUT
any bevy_playtest code (the feature is off; the optional dep is not
even linked). Plain `cargo test` activates the feature via the
self-dev-dep and runs the default battery.

## Modes

- Battery (zero-config): `cargo test`
- Authored scenario: `bevy_playtest::battery::run_and_expect_clean(
  binary, "playtests/my_scenario.json")` in `tests/playtest.rs`
- Debugging only (live logs, quick re-runs): `BEVY_PLAYTEST_SCENARIO=
  <scenario> cargo run --features playtest` — the default build is
  playtest-free
EOF
    if [ "$name" = "game_menu" ]; then
        cat >> "${target_dir}/README.md" << 'EOF'

## Synthetic journey extension (test-only)

Under the fixture crate feature `journey_actor` (off in the stock
fixture) this generated tree also compiles the committed
`src/journey_extension.rs`: it adds a synthetic `JourneyActor` spawned on
entering `GameState::Game`, a game-owned numeric `PlaytestProgress`
witness (`stage` 0/1/2), game-side `InputConsumptionWitness` recording
from the movement system, keyboard menu entry and movement input. The
`journey_nomove` feature disables only the displacement line; the
`journey_error` feature logs one unrelated ERROR. This extension proves
the harness journey contract on a fixture and does not make the stock
game_menu demo playable.
EOF
    fi
    if [ "$name" = "game_menu" ]; then
        python3 - "${target_dir}/README.md" << 'PYEOF'
import sys
path = sys.argv[1]
s = open(path).read()
s = s.replace(
    "upstream + TWO mechanical edits (both feature-gated\n  via cfg'd helper pairs):",
    "upstream + THREE mechanical edits (all feature-gated via\n  cfg'd helper pairs / modules):",
)
s = s.replace(
    "  2. `.add_plugins(playtest_plugins())` inserted before the final\n     `.run()` — the PlaytestPlugin under the feature, an empty tuple\n     otherwise.",
    "  2. `.add_plugins(playtest_plugins())` inserted before the final\n     `.run()` — the PlaytestPlugin under the feature, an empty tuple\n     otherwise.\n  3. `mod journey_extension;` and `.add_plugins(journey_extension::plugin)`\n     wire the committed synthetic extension source; its behavior is gated\n     behind `journey_actor` (off in the stock fixture).",
)
s = s.replace(
    "- **tests/playtest.rs** — one generated test running the battery.",
    "- **src/journey_extension.rs** — committed test-only synthetic journey\n  extension source (spawn/reset, `PlaytestProgress`, movement witness,\n  optional unrelated-ERROR regression). Preserved across regeneration.\n- **tests/playtest.rs** — committed battery test plus the synthetic\n  journey quartet/control tests (gated by the journey features).",
)
s = s.replace(
    "- **Cargo.toml** — optional `bevy_playtest` dep + `playtest` feature +\n  self-dev-dependency (activates the feature only for test builds).",
    "- **Cargo.toml** — optional `bevy_playtest` dep + `playtest` feature +\n  self-dev-dependency (activates the feature only for test builds), plus\n  `journey_actor` / `journey_nomove` / `journey_error` for the synthetic\n  journey extension.",
)
open(path, "w").write(s)
PYEOF
    fi
    sed "s/NAME/${name}/g" "${target_dir}/README.md" > "${target_dir}/README.md.tmp"
    mv "${target_dir}/README.md.tmp" "${target_dir}/README.md"

    echo "  Created: $target_dir/"
done

# 5. thetawave — the real-world Leafwing fixture: a ported
#    third-party game (Theta Wave, MIT — see
#    docs/reference/thetawave-fixture.md) whose tree lives in our
#    fork, fixture-shaped already. Extracted WHOLESALE at an immutable
#    pinned SHA — no feature-gated transform, no Cargo.toml
#    generation: the tree IS the fixture. The fork ships its own
#    tests/playtest.rs so fresh checkouts get a working test file,
#    but the COMMITTED copy here is canonical and hand-maintainable:
#    regeneration never lets the fork copy silently overwrite it.
#    Divergence between the two fails LOUDLY (escape hatch below).
# NOTE: the escape hatch deliberately avoids the `BEVY_PLAYTEST_`
# prefix — game binaries reject unknown `BEVY_PLAYTEST_*` vars
# (exit 3), so a leaked value must not poison test children.
THETAWAVE_REV="758653bc527a1a58738d303b42bc6c52bd661e84"
echo "Processing: thetawave (fork port @ ${THETAWAVE_REV})"
target_dir="${FIXTURES_DIR}/thetawave"
tmp_dir="$(mktemp -d)"
trap 'rm -rf "${tmp_dir}"' EXIT
curl -sfL --retry 3 --retry-delay 2 \
    "https://codeload.github.com/mcanevet/thetawave/tar.gz/${THETAWAVE_REV}" \
    -o "${tmp_dir}/thetawave.tar.gz" \
    || die "could not fetch thetawave port ${THETAWAVE_REV} from the fork"
# Preserve the canonical committed tests/playtest.rs across the tar
# overlay (the fork tree contains a copy that extraction would
# clobber it with).
committed_test="${target_dir}/tests/playtest.rs"
saved_test=""
if [[ -f "${committed_test}" ]]; then
    saved_test="${tmp_dir}/committed_playtest.rs"
    cp "${committed_test}" "${saved_test}"
fi
mkdir -p "${target_dir}"
tar -xzf "${tmp_dir}/thetawave.tar.gz" -C "${target_dir}" --strip-components=1
# Loud verification: the fork tree must arrive intact and
# fixture-shaped.
[ -f "${target_dir}/LICENSE.upstream" ] \
    || die "thetawave: LICENSE.upstream (MIT notice) missing from fork tree"
[ -f "${target_dir}/Cargo.toml" ] \
    || die "thetawave: Cargo.toml missing from fork tree"
[ -f "${target_dir}/src/main.rs" ] \
    || die "thetawave: game binary source missing from fork tree"
grep -q 'name = "fixture_thetawave"' "${target_dir}/Cargo.toml" \
    || die "thetawave: fixture package name missing from fork tree"
grep -q 'bevy_playtest' "${target_dir}/Cargo.toml" \
    || die "thetawave: playtest wiring missing from fork tree"
[ -f "${target_dir}/tests/playtest.rs" ] \
    || die "thetawave: tests/playtest.rs missing from fork tree"
# Canonical-copy check: the committed tests/playtest.rs is the
# hand-maintainable assertion file. If the fork copy diverges, restore
# the committed copy and fail LOUDLY — a silent overwrite would
# destroy hand-maintained assertions. Escape hatch:
# FETCH_THETAWAVE_ALLOW_TEST_DIVERGENCE=1 keeps the committed
# copy and continues (for experimentation only; CI never sets it).
if [[ -n "${saved_test}" ]] && ! cmp -s "${saved_test}" "${committed_test}"; then
    cp "${saved_test}" "${committed_test}"
    if [[ "${FETCH_THETAWAVE_ALLOW_TEST_DIVERGENCE:-0}" == "1" ]]; then
        echo "  WARNING: thetawave tests/playtest.rs diverges from the fork"
        echo "  copy at ${THETAWAVE_REV}; keeping the committed copy."
    else
        die "thetawave: committed tests/playtest.rs diverges from the fork copy at ${THETAWAVE_REV}.
Restore them to byte-identical (sync the fork branch, cut a new pinned
SHA, re-pin THETAWAVE_REV here) — or set
FETCH_THETAWAVE_ALLOW_TEST_DIVERGENCE=1 to proceed with the
committed copy anyway."
    fi
fi
echo "  Created: $target_dir/ (at pinned ${THETAWAVE_REV})"

# 6. Create fixtures workspace. NOTE: `known_answer` (hand-authored
#    planted-truth game) and `demon_stack` (hand-authored spatial
#    litmus game) are committed but NOT seeded by the loops above —
#    regeneration must preserve them or the workspace breaks.
#    Everything else, thetawave included, is fetch-managed.
cat > "${FIXTURES_DIR}/Cargo.toml" << 'WORKSPACE'
[workspace]
resolver = "2"
members = [
    "alien_cake_addict",
    "breakout",
    "contributors",
    "desk_toy",
    "demon_stack",
    "game_menu",
    "known_answer",
    "loading_screen",
    "mines",
    "thetawave",
]

[workspace.dependencies]
bevy = { version = "0.20.0" }

# Standard Bevy CI practice: no debug info for dev/profile builds
# cuts linker memory and build time dramatically.
[profile.dev]
debug = 0

[profile.release]
debug = 0
WORKSPACE

echo "Done. Fixtures generated under ${FIXTURES_DIR}/."
echo "Test:  cargo test --manifest-path fixtures/<name>/Cargo.toml"
