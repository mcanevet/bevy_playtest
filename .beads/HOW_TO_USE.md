# Using this ledger

This branch (`chore/beads-ledger`) holds the project's work ledger:
plans, decisions and open work for bevy_playtest, as
[beads](https://github.com/steveyegge/beads) issues in
`.beads/issues.jsonl`. It is never merged into `main`; delete the
branch when the ledger is no longer needed.

## Read it (without touching your main checkout)

```sh
git fetch origin chore/beads-ledger
git worktree add ../bevy_playtest-ledger origin/chore/beads-ledger
cd ../bevy_playtest-ledger
git switch -c chore/beads-ledger --track origin/chore/beads-ledger
export BEADS_DIR=$PWD/.beads
bd init --from-jsonl -p bp --skip-hooks --skip-agents --non-interactive
bd ready              # open work, highest priority first
bd show bp-q9i.7      # the latest review of main and its recommendations
```

`-p bp` keeps new issue IDs in the same `bp-` series. Always set
`BEADS_DIR` to this worktree's `.beads`: otherwise `bd` looks for a
database in your main checkout.

## Update it

```sh
export BEADS_DIR=/path/to/bevy_playtest-ledger/.beads
bd update <id> --status in_progress
bd close <id> --reason "Merged as #N (sha)."
bd create "..." -t task -p 2 --parent <epic> -d "..."
bd export -o .beads/issues.jsonl
git add .beads/issues.jsonl && git commit -m "chore(beads): ..." && git push
```

The Dolt database under `.beads/embeddeddolt` is local and ignored by
git: `.beads/issues.jsonl` is the shared copy. Export and push after
every change; pull and re-import (`bd import .beads/issues.jsonl`)
before starting work on another machine.

## Where to start

- `bp-q9i` is the top-level goal; its description has the ground rules
  (per-PR consent, no local full test/evaluation runs, final review
  before merging).
- `bp-q9i.7` is the review of `main` on 2026-12-04, with its
  recommendations in priority order.
- `bp-q9i.7.2` records the decision to put oracles before exploration
  (dogfooding vote), and the caveat to revisit it.
