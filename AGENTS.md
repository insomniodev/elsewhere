# Agents

## Make

The Makefile is the entry point for the project's scripts and procedures;
`make` lists the targets. Use a target where there is one.

- `make doctor` reports whether the machine is ready and changes nothing. Run
  it before work that builds or runs the app; if it says "not ready", stop and
  tell the user what is missing.
- `make setup` installs the pinned toolchain, fetches dependencies, then builds
  and runs the app once. It needs the network and writes outside the repo, so
  the user runs it.
- `make check` runs what CI runs: formatting, lints, tests. Run it before every
  commit.

## Running the app

Drive and screenshot the app with `scripts/sandbox.sh`, which runs it in a
private headless sway session. Don't control the live desktop (COSMIC) with
xdotool, ydotool or cosmic-screenshot; they fail there.

```sh
scripts/sandbox.sh launch      # build and open the app
scripts/sandbox.sh click 58 534
scripts/sandbox.sh shot name   # prints the PNG path
scripts/sandbox.sh down
```

Call the script directly, one call per command, never through `make`, a
wrapper or an `&&` chain. Under Claude Code's Bash sandbox it only works when
excluded from it (`"excludedCommands": ["scripts/sandbox.sh *"]` under
`sandbox` in the user's settings), and only a direct call matches that: the
session it starts does not survive from one sandboxed command to the next.

Usage and gotchas: [.claude/skills/sandbox/SKILL.md](.claude/skills/sandbox/SKILL.md).
